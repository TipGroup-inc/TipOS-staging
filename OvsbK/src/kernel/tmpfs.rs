//! tmpfs minimo: arquivos gravaveis em `/tmp/` (memoria).
//!
//! O initramfs e somente-leitura, mas o X server precisa criar
//! arquivos em `/tmp/` (lock `/tmp/.tX0-lock`, diretorio de socket
//! `/tmp/.X11-unix/`). Este modulo mantem um punhado de arquivos
//! pequenos em RAM (nome + conteudo), sem persistencia e sem
//! diretorios (o `/tmp/` em si e tratado como diretorio virtual
//! pelo VFS). Criado 2026-12-04 (Fase 6, Xfbdev).

/// Maximo de arquivos simultaneos em /tmp.
pub const TMP_MAX_FILES: usize = 16;
/// Tamanho maximo de cada arquivo (o lock do X tem poucos bytes).
/// Tamanho maximo de um arquivo em /tmp. Era 4096: o xkbcomp escreve o
/// keymap compilado em /tmp/server-0.xkm (~12 KB) e o tmpfs truncava
/// em 4 KB, corrompendo o keymap ("Failed to compile keymap",
/// 2026-12-04). 64 KB cobre o .xkm e os locks/sockets do X.
pub const TMP_MAX_SIZE: usize = 65536;
/// Tamanho maximo do nome (sem o "/tmp/").
pub const TMP_MAX_NAME: usize = 64;

#[derive(Copy, Clone)]
struct TmpFile {
    name: [u8; TMP_MAX_NAME],
    name_len: usize,
    data: [u8; TMP_MAX_SIZE],
    len: usize,
    used: bool,
}

static mut TMP_FILES: [TmpFile; TMP_MAX_FILES] = [TmpFile {
    name: [0u8; TMP_MAX_NAME],
    name_len: 0,
    data: [0u8; TMP_MAX_SIZE],
    len: 0,
    used: false,
}; TMP_MAX_FILES];

/// Diretorios criados por mkdir() em /tmp/ (ex.: `.X11-unix`).
/// O X faz `mkdir("/tmp/.X11-unix", 0777)` e depois `stat()` no
/// diretorio, exigindo modo 01777 (sticky + rwxrwxrwx) — sem um
/// registro, o stat nao achava o diretorio (o mkdir so retornava 0)
/// e o X imprimia `_XSERVTransmkdir: ERROR: Mode of /tmp/.X11-unix
/// should be set to 1777` a cada boot. Criado 2026-12-04.
pub const TMP_MAX_DIRS: usize = 8;

#[derive(Copy, Clone)]
struct TmpDir {
    name: [u8; TMP_MAX_NAME],
    name_len: usize,
    mode: u32,
    used: bool,
}

static mut TMP_DIRS: [TmpDir; TMP_MAX_DIRS] = [TmpDir {
    name: [0u8; TMP_MAX_NAME],
    name_len: 0,
    mode: 0,
    used: false,
}; TMP_MAX_DIRS];

/// Registra um diretorio criado por mkdir() em /tmp/. `mode` e o
/// modo passado ao mkdir (ex.: 0777). Retorna true se registrou.
pub fn tmp_mkdir(name: &[u8], mode: u32) -> bool {
    if name.len() > TMP_MAX_NAME || name.is_empty() {
        return false;
    }
    if tmp_lookup_dir(name).is_some() {
        return true; // ja existe (mkdir retorna EEXIST no Linux, mas o
                     // X so precisa que o stat depois funcione)
    }
    unsafe {
        for d in TMP_DIRS.iter_mut() {
            if !d.used {
                d.name[..name.len()].copy_from_slice(name);
                d.name_len = name.len();
                d.mode = mode;
                d.used = true;
                return true;
            }
        }
    }
    false
}

/// Procura um diretorio registrado. Retorna o modo do mkdir.
pub fn tmp_lookup_dir(name: &[u8]) -> Option<u32> {
    if name.len() > TMP_MAX_NAME {
        return None;
    }
    unsafe {
        for d in TMP_DIRS.iter() {
            if d.used && d.name_len == name.len() && d.name[..name.len()] == *name {
                return Some(d.mode);
            }
        }
    }
    None
}

/// Atualiza o modo de um diretorio registrado (chmod). O X faz
/// mkdir("/tmp/.X11-unix", 01777) e depois chmod(..., 01777) p/
/// garantir o sticky bit; sem o chmod o trans_mkdir imprimia o erro
/// de modo a cada boot (2026-12-04). Retorna true se achou o dir.
pub fn tmp_chmod_dir(name: &[u8], mode: u32) -> bool {
    if name.len() > TMP_MAX_NAME {
        return false;
    }
    unsafe {
        for d in TMP_DIRS.iter_mut() {
            if d.used && d.name_len == name.len() && d.name[..name.len()] == *name {
                d.mode = mode;
                return true;
            }
        }
    }
    false
}

/// Procura um arquivo pelo nome (sem o "/tmp/"). Retorna o indice.
pub fn tmp_lookup(name: &[u8]) -> Option<usize> {
    if name.len() > TMP_MAX_NAME {
        return None;
    }
    unsafe {
        for (i, f) in TMP_FILES.iter().enumerate() {
            if f.used && f.name_len == name.len() && f.name[..name.len()] == *name {
                return Some(i);
            }
        }
    }
    None
}

/// Cria um arquivo vazio. Retorna o indice ou None (sem espaco).
pub fn tmp_create(name: &[u8]) -> Option<usize> {
    if name.len() > TMP_MAX_NAME || name.is_empty() {
        return None;
    }
    if tmp_lookup(name).is_some() {
        return None;
    }
    unsafe {
        for (i, f) in TMP_FILES.iter_mut().enumerate() {
            if !f.used {
                f.name[..name.len()].copy_from_slice(name);
                f.name_len = name.len();
                f.len = 0;
                f.used = true;
                return Some(i);
            }
        }
    }
    None
}

/// Le `max` bytes a partir de `off`. Retorna o numero de bytes lidos.
pub fn tmp_read(idx: usize, off: usize, buf: *mut u8, max: usize) -> usize {
    unsafe {
        if idx >= TMP_MAX_FILES || !TMP_FILES[idx].used {
            return 0;
        }
        let f = &TMP_FILES[idx];
        if off >= f.len {
            return 0;
        }
        let n = core::cmp::min(max, f.len - off);
        core::ptr::copy_nonoverlapping(f.data.as_ptr().add(off), buf, n);
        n
    }
}

/// Escreve `len` bytes em `off` (estende o arquivo). Retorna bytes escritos.
pub fn tmp_write(idx: usize, off: usize, data: *const u8, len: usize) -> usize {
    unsafe {
        if idx >= TMP_MAX_FILES || !TMP_FILES[idx].used {
            return 0;
        }
        let f = &mut TMP_FILES[idx];
        if off >= TMP_MAX_SIZE {
            return 0;
        }
        let n = core::cmp::min(len, TMP_MAX_SIZE - off);
        core::ptr::copy_nonoverlapping(data, f.data.as_mut_ptr().add(off), n);
        if off + n > f.len {
            f.len = off + n;
        }
        n
    }
}

/// Tamanho atual do arquivo.
pub fn tmp_len(idx: usize) -> usize {
    unsafe {
        if idx >= TMP_MAX_FILES || !TMP_FILES[idx].used {
            return 0;
        }
        TMP_FILES[idx].len
    }
}

/// Zera o conteudo (O_TRUNC).
pub fn tmp_truncate(idx: usize) {
    unsafe {
        if idx < TMP_MAX_FILES && TMP_FILES[idx].used {
            TMP_FILES[idx].len = 0;
        }
    }
}

/// Remove um arquivo. Retorna true se existia.
pub fn tmp_unlink(name: &[u8]) -> bool {
    if let Some(idx) = tmp_lookup(name) {
        unsafe {
            TMP_FILES[idx].used = false;
            TMP_FILES[idx].len = 0;
            TMP_FILES[idx].name_len = 0;
        }
        return true;
    }
    false
}

/// Cria um link (nome novo) para um arquivo existente, copiando o
/// conteudo (o tmpfs e plano; links compartilham conteudo por copia).
/// O X usa link() p/ renomear .tX0-lock -> .X0-lock. Retorna true.
pub fn tmp_link(old: &[u8], new: &[u8]) -> bool {
    if new.is_empty() || new.len() > TMP_MAX_NAME {
        return false;
    }
    if tmp_lookup(new).is_some() {
        return false; // EEXIST
    }
    let src = match tmp_lookup(old) {
        Some(i) => i,
        None => return false,
    };
    unsafe {
        // NUNCA copiar `TMP_FILES[src].data` ([u8; 65536]) por valor:
        // isso cria um array de 64 KB na STACK do kernel (8 KB por
        // processo) e o memcpy estoura a stack do processo atual para
        // baixo, destruindo a stack de kernel do processo vizinho.
        // Bug real (2026-12-04): o `link()` do X p/ o lock
        // (/tmp/.X0-lock) zerava a stack inteira do pai (pid 5) e ele
        // crashava com EXC vec=6 rip=0x0 no `iretq` de retorno do
        // yield — diagnosticado com watchpoint de hardware (DR0) em
        // 0x07004000, que pegou o memcpy em tmp_link com dst na arena
        // de stacks. Copia direto da origem p/ o destino, sem
        // intermediario na stack (ponteiros crus: o borrow do src
        // termina ao criar o ponteiro, antes do iter_mut).
        let src_data = TMP_FILES[src].data.as_ptr();
        let src_len = TMP_FILES[src].len;
        for f in TMP_FILES.iter_mut() {
            if !f.used {
                f.name[..new.len()].copy_from_slice(new);
                f.name_len = new.len();
                core::ptr::copy_nonoverlapping(src_data, f.data.as_mut_ptr(), TMP_MAX_SIZE);
                f.len = src_len;
                f.used = true;
                return true;
            }
        }
    }
    false
}

/// Lista os nomes dos arquivos (para getdents de /tmp).
/// Escreve os nomes em `out` (separados por '\0') e retorna a contagem.
pub fn tmp_list_names(out: &mut [u8]) -> usize {
    let mut n = 0usize;
    let mut pos = 0usize;
    unsafe {
        for f in TMP_FILES.iter() {
            if !f.used {
                continue;
            }
            if pos + f.name_len + 1 > out.len() {
                break;
            }
            out[pos..pos + f.name_len].copy_from_slice(&f.name[..f.name_len]);
            out[pos + f.name_len] = 0;
            pos += f.name_len + 1;
            n += 1;
        }
    }
    n
}
