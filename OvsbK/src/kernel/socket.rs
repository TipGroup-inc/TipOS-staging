// OvsbOS ORRA - Sockets Unix (AF_UNIX, stream) em kernel (Fase 5).
//
// Transporte simples para o servidor X falar com os clientes (e para
// o shell/testes): cada endpoint tem um ring buffer de 4 KB e um peer.
// `socket()` cria um endpoint; `bind()` registra um caminho;
// `listen()` marca o endpoint como ouvinte; `connect()` procura o
// ouvinte pelo caminho e cria o par (endpoint aceito + endpoint do
// cliente); `accept()` bloqueia (yield) ate haver um cliente.
// `read`/`write` em fds de socket copiam pelo ring buffer do peer.
//
// Sem FS real: os caminhos vivem so nesta tabela (max 64 bytes).
// Sem `shutdown`/`poll` de escrita: write bloqueia (yield) ate haver
// espaco. Single-core cooperativo: tudo sob um `spin::Mutex`.
//
// **Caminho do Codigo:** `src/kernel/socket.rs`
// **Depende de:** [process.rs](process.rs.md) (scheduler p/ bloqueio)
// **E dependencia de:** [syscall.rs](syscall.rs.md) (socket/bind/
//   listen/accept/connect/read/write/poll)

use spin::Mutex;

const MAX_ENDPOINTS: usize = 64;
const BUF_SIZE: usize = 4096;
const MAX_PATH: usize = 64;
/// Fila de accept por ouvinte. 16 (era 4): o desktop conecta varios
/// clientes quase ao mesmo tempo (fvwm + modulos + st) e com 4 a
/// 5a conexao ja era recusada (ECONNREFUSED) antes do X aceitar.
const MAX_PENDING: usize = 16;

#[derive(Clone, Copy)]
struct Endpoint {
    used: bool,
    /// Quantidade de fds referenciando este endpoint (dup compartilha).
    refs: u16,
    listener: bool,
    path: [u8; MAX_PATH],
    path_len: usize,
    peer: Option<usize>,
    buf: [u8; BUF_SIZE],
    head: usize,
    tail: usize,
    /// Fila de clientes esperando accept (endpoints do servidor).
    pending: [usize; MAX_PENDING],
    pending_count: usize,
}

impl Endpoint {
    const fn empty() -> Self {
        Endpoint {
            used: false,
            refs: 0,
            listener: false,
            path: [0; MAX_PATH],
            path_len: 0,
            peer: None,
            buf: [0; BUF_SIZE],
            head: 0,
            tail: 0,
            pending: [0; MAX_PENDING],
            pending_count: 0,
        }
    }

    fn available(&self) -> usize {
        (self.head + BUF_SIZE - self.tail) % BUF_SIZE
    }

    fn free_space(&self) -> usize {
        BUF_SIZE - 1 - self.available()
    }
}

static ENDPOINTS: Mutex<[Endpoint; MAX_ENDPOINTS]> = Mutex::new([Endpoint::empty(); MAX_ENDPOINTS]);

fn path_eq(a: &[u8], b: &[u8]) -> bool {
    a.len() == b.len() && a.iter().zip(b.iter()).all(|(x, y)| x == y)
}

/// Cria um endpoint. Retorna o indice ou None (tabela cheia).
pub fn create() -> Option<usize> {
    let mut eps = ENDPOINTS.lock();
    for (i, ep) in eps.iter_mut().enumerate() {
        if !ep.used {
            *ep = Endpoint::empty();
            ep.used = true;
            ep.refs = 1;
            return Some(i);
        }
    }
    None
}

/// Mais uma referencia a um endpoint (fd_dup/dup2 compartilham).
pub fn add_ref(idx: usize) {
    let mut eps = ENDPOINTS.lock();
    if idx < MAX_ENDPOINTS && eps[idx].used {
        eps[idx].refs = eps[idx].refs.saturating_add(1);
    }
}

/// Libera um endpoint (e desvincula o peer, se houver). Com refcount:
/// so libera de verdade quando a ultima referencia fecha.
pub fn destroy(idx: usize) {
    let mut eps = ENDPOINTS.lock();
    if idx >= MAX_ENDPOINTS || !eps[idx].used {
        return;
    }
    if eps[idx].refs > 1 {
        eps[idx].refs -= 1;
        return;
    }
    if let Some(peer) = eps[idx].peer {
        if peer < MAX_ENDPOINTS {
            eps[peer].peer = None;
        }
    }
    eps[idx] = Endpoint::empty();
}

/// Registra um caminho num endpoint (bind). False se o caminho ja
/// existir ou for grande demais.
pub fn bind(idx: usize, path: &[u8]) -> bool {
    if path.is_empty() || path.len() >= MAX_PATH {
        return false;
    }
    let mut eps = ENDPOINTS.lock();
    if idx >= MAX_ENDPOINTS || !eps[idx].used {
        return false;
    }
    for ep in eps.iter() {
        if ep.used && ep.path_len > 0 && path_eq(&ep.path[..ep.path_len], path) {
            return false;
        }
    }
    eps[idx].path[..path.len()].copy_from_slice(path);
    eps[idx].path_len = path.len();
    true
}

pub fn listen(idx: usize) -> bool {
    let mut eps = ENDPOINTS.lock();
    if idx >= MAX_ENDPOINTS || !eps[idx].used {
        return false;
    }
    eps[idx].listener = true;
    true
}

/// Conecta ao ouvinte do caminho: cria o endpoint do lado do servidor
/// (que o accept vai devolver) e liga os peers. Retorna o indice do
/// endpoint do servidor, ou None sem ouvinte.
pub fn connect(path: &[u8]) -> Option<usize> {
    let mut eps = ENDPOINTS.lock();
    let mut listener = None;
    for (i, ep) in eps.iter().enumerate() {
        if ep.used && ep.listener && ep.path_len > 0 && path_eq(&ep.path[..ep.path_len], path) {
            listener = Some(i);
            break;
        }
    }
    let listener = listener?;
    // Endpoint do servidor (lado do accept).
    let mut server = None;
    for (i, ep) in eps.iter_mut().enumerate() {
        if !ep.used {
            *ep = Endpoint::empty();
            ep.used = true;
            ep.refs = 1;
            server = Some(i);
            break;
        }
    }
    let server = server?;
    // O endpoint do cliente e quem chamou connect: ele e o `peer`
    // do servidor; o cliente completa o par em `finish_connect`.
    let pc = eps[listener].pending_count;
    if pc >= MAX_PENDING {
        eps[server] = Endpoint::empty();
        return None;
    }
    eps[listener].pending[pc] = server;
    eps[listener].pending_count = pc + 1;
    Some(server)
}

/// Completa o connect do lado do cliente: liga o endpoint do cliente
/// ao endpoint do servidor criado por `connect`. Chamar com o indice
/// do endpoint do cliente e o indice devolvido por `connect`.
pub fn finish_connect(client: usize, server: usize) {
    let mut eps = ENDPOINTS.lock();
    if client < MAX_ENDPOINTS && server < MAX_ENDPOINTS {
        eps[client].peer = Some(server);
        eps[server].peer = Some(client);
    }
}

/// Accept: retira o cliente pendente do ouvinte. Retorna o indice do
/// endpoint do servidor (o fd do accept) ou None sem cliente.
pub fn accept(listener: usize) -> Option<usize> {
    let mut eps = ENDPOINTS.lock();
    if listener >= MAX_ENDPOINTS || !eps[listener].used || !eps[listener].listener {
        return None;
    }
    if eps[listener].pending_count == 0 {
        return None;
    }
    let server = eps[listener].pending[0];
    for i in 1..eps[listener].pending_count {
        eps[listener].pending[i - 1] = eps[listener].pending[i];
    }
    eps[listener].pending_count -= 1;
    Some(server)
}

/// Ha cliente esperando accept neste ouvinte?
pub fn has_pending(listener: usize) -> bool {
    let eps = ENDPOINTS.lock();
    listener < MAX_ENDPOINTS && eps[listener].used && eps[listener].pending_count > 0
}

/// Escreve bytes no buffer do peer (o peer le depois). Retorna os
/// bytes escritos (0 sem peer ou sem espaco).
/// NOTA (2026-12-04): retornar -EAGAIN aqui quebrou o Xfbdev (heap
/// corrompido no musl, GPF em 0x6a7ac3) — em investigacao; por ora volta
/// a retornar 0. O loop de writev do X e contido pelo tick_hook().
pub fn write_to(idx: usize, data: &[u8]) -> usize {
    let mut eps = ENDPOINTS.lock();
    if idx >= MAX_ENDPOINTS || !eps[idx].used {
        return 0;
    }
    let peer = match eps[idx].peer {
        Some(p) => p,
        None => return 0,
    };
    if peer >= MAX_ENDPOINTS || !eps[peer].used {
        return 0;
    }
    let free = eps[peer].free_space();
    let n = core::cmp::min(data.len(), free);
    for i in 0..n {
        let pos = eps[peer].head;
        eps[peer].buf[pos] = data[i];
        eps[peer].head = (pos + 1) % BUF_SIZE;
    }
    n
}

/// Le bytes do buffer deste endpoint. Retorna os bytes lidos.
pub fn read_from(idx: usize, out: &mut [u8]) -> usize {
    let mut eps = ENDPOINTS.lock();
    if idx >= MAX_ENDPOINTS || !eps[idx].used {
        return 0;
    }
    let avail = eps[idx].available();
    let n = core::cmp::min(out.len(), avail);
    for i in 0..n {
        let pos = eps[idx].tail;
        out[i] = eps[idx].buf[pos];
        eps[idx].tail = (pos + 1) % BUF_SIZE;
    }
    n
}

/// Le bytes do buffer deste endpoint direto p/ um endereco (em geral
/// o buffer do usuario, ja validado pelo chamador). Retorna os bytes
/// lidos. Existe porque o `do_read` copiava via `tmp = [0u8; 4096]`
/// na stack de kernel: a cadeia do `read` (stub + dispatch + do_read)
/// ja usa ~4,2 KB da stack de 8 KB e o `tmp` estourava o fundo em
/// 168 bytes, zerando o topo da stack vizinha (watchpoint no ptyio,
/// 2026-12-04: memset 4096 bytes em 0x0E003F58, base da stack do pid 5).
/// Sem o `tmp`, o caminho do `read` usa ~200 bytes de stack.
pub fn read_from_raw(idx: usize, dst: *mut u8, max: usize) -> usize {
    let mut eps = ENDPOINTS.lock();
    if idx >= MAX_ENDPOINTS || !eps[idx].used {
        return 0;
    }
    let avail = eps[idx].available();
    let n = core::cmp::min(max, avail);
    for i in 0..n {
        let pos = eps[idx].tail;
        unsafe {
            *dst.add(i) = eps[idx].buf[pos];
        }
        eps[idx].tail = (pos + 1) % BUF_SIZE;
    }
    n
}

/// Ha espaco para escrever neste endpoint (peer vivo e com espaco)?
/// Usado pelo poll() p/ POLLOUT. Um listener (sem peer) nao e gravavel.
pub fn writable(idx: usize) -> bool {
    let eps = ENDPOINTS.lock();
    if idx >= MAX_ENDPOINTS || !eps[idx].used {
        return false;
    }
    match eps[idx].peer {
        Some(p) => p < MAX_ENDPOINTS && eps[p].used && eps[p].free_space() > 0,
        None => false,
    }
}

/// O peer deste endpoint morreu (foi destruido)? Um listener (peer
/// None por natureza) nunca conta como morto.
pub fn peer_died(idx: usize) -> bool {
    let eps = ENDPOINTS.lock();
    if idx >= MAX_ENDPOINTS || !eps[idx].used || eps[idx].listener {
        return false;
    }
    match eps[idx].peer {
        Some(p) => p >= MAX_ENDPOINTS || !eps[p].used,
        None => false,
    }
}
pub fn peer_alive(idx: usize) -> bool {
    let eps = ENDPOINTS.lock();
    if idx >= MAX_ENDPOINTS || !eps[idx].used {
        return false;
    }
    match eps[idx].peer {
        Some(p) => p < MAX_ENDPOINTS && eps[p].used,
        None => false,
    }
}

/// Ha dados para ler neste endpoint?
pub fn readable(idx: usize) -> bool {
    let eps = ENDPOINTS.lock();
    idx < MAX_ENDPOINTS && eps[idx].used && eps[idx].available() > 0
}
