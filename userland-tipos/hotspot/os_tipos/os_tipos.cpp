// TipOS :: os_tipos.cpp - camada os do HotSpot para o TipOS.
//
// Roda em ring 3 (processo de userland) e fala com o kernel pela ABI
// NATIVA (int 0x80), via tipos_libc/tipos_abi - nada de camada Linux.
//
// **Caminho do Codigo:** `userland-tipos/hotspot/os_tipos/os_tipos.cpp`
// **Depende de:** [tipos_abi.hpp](tipos_abi.hpp), [tipos_libc.cpp](tipos_libc.cpp)

#include "runtime/os.hpp"
#include "memory/allocation.hpp"
#include "utilities/globalDefinitions.hpp"
#include "jvmtifiles/jvmti.h"
#include "runtime/park.hpp"
#include "runtime/mutex.hpp"
#include "runtime/semaphore.hpp"
#include "runtime/osThread.hpp"
#include "runtime/thread.hpp"
#include "runtime/javaThread.hpp"
#include "runtime/mutexLocker.hpp"
#include "runtime/threadCrashProtection.hpp"
#include "runtime/arguments.hpp"

#include "tipos_abi.hpp"

constexpr size_t PAGE = 4096;

// ---------------------------------------------------------------------------
// Init
// ---------------------------------------------------------------------------
// O loader do TipOS não roda .init_array (construtores estáticos do C++),
// então os statics do HotSpot que dependem de inicialização dinâmica ficam
// zerados. Os streams default do tty são inicializados como `= stderr`/
// `= stdout` no Linux; aqui acertamos na mão (são privados, acesso pelo
// nome mangled).
extern "C" void* _ZN13defaultStream13_error_streamE;
extern "C" void* _ZN13defaultStream14_output_streamE;

void os::init(void) {
  OSInfo::set_vm_page_size(PAGE);
  OSInfo::set_vm_allocation_granularity(PAGE);
  os::set_processor_count(1);
  // Conjunto de page sizes do OS (o code cache/virtual space consulta):
  // no TipOS só a página normal de 4 KB.
  _page_sizes.add(PAGE); // 4 KB (membro privado: acesso de dentro do os::init)
  _ZN13defaultStream13_error_streamE = stderr;
  _ZN13defaultStream14_output_streamE = stdout;
}

jint os::init_2(void) {
  // No Linux isso é feito no fim do os::init_2 (os_linux.cpp); sem isso o
  // assert "Too early!" do Mutex dispara no fastdebug.
  DEBUG_ONLY(os::set_mutex_init_done();)
  return JNI_OK;
}

void os::init_system_properties_values() {
  // Sem launcher no TipOS: a raiz do "rootfs" é "/".
  Arguments::set_java_home("/");
  // Define o boot class path a partir de java.home: stat("/lib/modules")
  // e Arguments::set_boot_class_path(jimage, true). SEM isso o
  // ClasspathStream do classLoader_init1 recebe nullptr e a VM morre
  // com cr2=0 (o jimage abria, mas o caminho do boot não era montado).
  os::set_boot_path('/', ':');
}

int os::active_processor_count() { return 1; }

intx os::current_thread_id() { return static_cast<intx>(tipos_abi::gettid()); }

uint os::processor_id() { return 0; }

// ---------------------------------------------------------------------------
// Memória: mmap anônimo da ABI nativa.
// Os wrappers genéricos (reserve/commit/release/realloc/malloc) vivem em
// share/runtime/os.cpp e chamam os pd_* abaixo + a libc.
// ---------------------------------------------------------------------------
char* os::pd_reserve_memory(size_t bytes, bool executable) {
  if (bytes == 0) return nullptr;
  int prot = tipos_abi::PROT_READ | tipos_abi::PROT_WRITE |
             (executable ? tipos_abi::PROT_EXEC : 0);
  long p = tipos_abi::mmap(nullptr, bytes, prot,
                          tipos_abi::MAP_PRIVATE | tipos_abi::MAP_ANONYMOUS,
                          -1, 0);
  if (p < 0 && p > -4096) return nullptr; // -errno
  return reinterpret_cast<char*>(p);
}

char* os::pd_attempt_reserve_memory_at(char* addr, size_t bytes, bool executable) {
  (void)addr;
  return os::pd_reserve_memory(bytes, executable);
}

bool os::pd_commit_memory(char* addr, size_t bytes, bool executable) {
  (void)addr; (void)bytes; (void)executable;
  return true; // mmap já entrega tudo mapeado
}

bool os::pd_commit_memory(char* addr, size_t size, size_t alignment_hint,
                          bool executable) {
  (void)addr; (void)size; (void)alignment_hint; (void)executable;
  return true;
}

bool os::pd_uncommit_memory(char* addr, size_t bytes, bool executable) {
  (void)addr; (void)bytes; (void)executable;
  return true;
}

bool os::pd_release_memory(char* addr, size_t bytes) {
  if (addr == nullptr || bytes == 0) return true;
  tipos_abi::munmap(addr, bytes);
  return true;
}

char* os::pd_map_memory(int fd, const char* file_name, size_t file_offset,
                        char* addr, size_t bytes, bool read_only,
                        bool allow_exec) {
  (void)fd; (void)file_name; (void)file_offset; (void)addr; (void)bytes;
  (void)read_only; (void)allow_exec;
  return nullptr; // bring-up: sem backing de arquivo por aqui (jimage é VFS)
}

bool os::pd_unmap_memory(char* addr, size_t bytes) {
  (void)addr; (void)bytes;
  return true;
}

size_t os::reserve_memory_limit() { return static_cast<size_t>(-1); }
size_t os::commit_memory_limit() { return static_cast<size_t>(-1); }

// ---------------------------------------------------------------------------
// Tempo (PIT do TipOS, ns desde o boot)
// ---------------------------------------------------------------------------
jlong os::javaTimeNanos() { return static_cast<jlong>(tipos_abi::clock_ns()); }
jlong os::javaTimeMillis() { return os::javaTimeNanos() / 1000000; }
double os::elapsedTime() { return static_cast<double>(os::javaTimeNanos()) / 1e9; }
jlong os::elapsed_counter() { return os::javaTimeNanos(); }
jlong os::elapsed_frequency() { return 1000000000LL; }

void os::javaTimeNanos_info(jvmtiTimerInfo* info_ptr) {
  info_ptr->max_value = max_jlong;
  info_ptr->may_skip_forward = JNI_FALSE;
  info_ptr->may_skip_backward = JNI_FALSE;
  info_ptr->kind = JVMTI_TIMER_ELAPSED;
  info_ptr->reserved1 = 0;
  info_ptr->reserved2 = 0;
}

jlong os::current_thread_cpu_time() { return os::javaTimeNanos(); }
jlong os::thread_cpu_time(Thread* t) { (void)t; return os::javaTimeNanos(); }
jlong os::current_thread_cpu_time(bool user_sys_cpu_time) {
  (void)user_sys_cpu_time;
  return os::javaTimeNanos();
}
jlong os::thread_cpu_time(Thread* t, bool user_sys_cpu_time) {
  (void)t; (void)user_sys_cpu_time;
  return os::javaTimeNanos();
}
bool os::is_thread_cpu_time_supported() { return true; }
void os::current_thread_cpu_time_info(jvmtiTimerInfo* info_ptr) {
  os::javaTimeNanos_info(info_ptr);
}
void os::thread_cpu_time_info(jvmtiTimerInfo* info_ptr) {
  os::javaTimeNanos_info(info_ptr);
}

// ---------------------------------------------------------------------------
// Abort / console
// ---------------------------------------------------------------------------
[[noreturn]] void os::abort(bool dump_core, const void* siginfo, const void* context) {
  (void)dump_core; (void)siginfo; (void)context;
  ::printf("HotSpot os::abort\n");
  tipos_abi::exit(134);
}

[[noreturn]] void os::die() {
  ::printf("HotSpot os::die\n");
  tipos_abi::exit(134);
}

[[noreturn]] void os::exit(int num) { tipos_abi::exit(num); }

ssize_t os::pd_write(int fd, const void* buf, size_t nBytes) {
  return static_cast<ssize_t>(tipos_abi::write(fd, buf, nBytes));
}

void os::pd_print_cpu_info(outputStream* st, char* buf, size_t buflen) {
  (void)buf; (void)buflen;
  st->print("TipOS single-core (x86_64)");
}

size_t os::lasterror(char* buf, size_t len) {
  if (buf != nullptr && len > 0) buf[0] = '\0';
  return 0;
}

void os::check_core_dump_prerequisites(char* buffer, size_t bufferSize, bool check_only) {
  (void)check_only;
  if (buffer != nullptr && bufferSize > 0) buffer[0] = '\0';
}
int os::get_core_path(char* buffer, size_t bufferSize) {
  (void)buffer; (void)bufferSize;
  return 0;
}

// ---------------------------------------------------------------------------
// Stack do thread atual
// ---------------------------------------------------------------------------
void os::current_stack_base_and_size(address* base, size_t* size) {
  uint64_t sp;
  __asm__ __volatile__("mov %%rsp, %0" : "=r"(sp));
  // Slots de 1 MB alinhados a 1 MB na arena de stacks (process.rs).
  constexpr uint64_t kStackSize = 1024 * 1024;
  *base = reinterpret_cast<address>((sp & ~(kStackSize - 1)) + kStackSize);
  *size = kStackSize;
}

void os::naked_short_sleep(jlong ms) { tipos_abi::sleep_ns(static_cast<uint64_t>(ms) * 1000000ULL); }
void os::naked_short_nanosleep(jlong ns) { tipos_abi::sleep_ns(static_cast<uint64_t>(ns)); }
[[noreturn]] void os::infinite_sleep() {
  for (;;) {
    __asm__ __volatile__("cli; hlt");
  }
}

// ---------------------------------------------------------------------------
// Park / Event / Monitor sobre futex (ABI nativa 34)
// ---------------------------------------------------------------------------
void PlatformEvent::park() {
  for (;;) {
    if (AtomicAccess::load(&_event) != 0) { _event = 0; return; }
    tipos_abi::futex(&_event, 0, 0, nullptr);
  }
}
int PlatformEvent::park(jlong millis) {
  if (millis <= 0) { park(); return 0; }
  unsigned long ts[2] = {static_cast<unsigned long>(millis / 1000),
                         static_cast<unsigned long>(millis % 1000) * 1000000UL};
  for (;;) {
    if (AtomicAccess::load(&_event) != 0) { _event = 0; return 0; }
    long r = tipos_abi::futex(&_event, 0, 0, ts);
    if (r == -110) return -1; // ETIMEDOUT
  }
}
int PlatformEvent::park_nanos(jlong nanos) {
  return park(nanos / 1000000 + 1);
}
void PlatformEvent::unpark() {
  AtomicAccess::release_store(&_event, 1);
  tipos_abi::futex(&_event, 1, 1, nullptr);
}

void Parker::park(bool isAbsolute, jlong time) {
  (void)isAbsolute; (void)time;
  while (AtomicAccess::load(&_counter) == 0) {
    tipos_abi::futex(&_counter, 0, 0, nullptr);
  }
  _counter = 0;
}
void Parker::unpark() {
  AtomicAccess::release_store(&_counter, 1);
  tipos_abi::futex(&_counter, 1, 1, nullptr);
}

int PlatformMonitor::wait(uint64_t millis) {
  // millis == 0 = espera sem limite (convencao do HotSpot).
  unsigned long ts[2] = {static_cast<unsigned long>(millis / 1000),
                         static_cast<unsigned long>(millis % 1000) * 1000000UL};
  // Lê a sequência ANTES de soltar o mutex: o valor lido é o que o
  // futex compara atomicamente ao dormir. Ler depois do unlock abre a
  // janela em que um notify() já incrementou _notify e o waiter dorme
  // esperando um evento que passou (lost wakeup, travava o init da VM).
  int ret = 0;
  int seq = AtomicAccess::load(&_notify);
  // O mutex é solto durante a espera (semântica de pthread_cond_wait):
  // sem isso o thread que deveria notificar nunca entra no monitor.
  unlock();
  long r = tipos_futex_wait((void*)&_notify, (unsigned int)seq,
                           millis == 0 ? nullptr : ts);
  if (r == -110) ret = -1; // ETIMEDOUT (o resto = acordou/spurious)
  lock();
  return ret;
}

// ---------------------------------------------------------------------------
// OSThread
// ---------------------------------------------------------------------------
OSThread::OSThread()
    : _thread_id(0), _startThread_lock(new Monitor(Mutex::event, "startThread_lock")) {}
OSThread::~OSThread() {
  delete _startThread_lock;
}

// ---------------------------------------------------------------------------
// Threads (2026-12-12)
//
// O espaço de endereço é ÚNICO: uma "thread" é um fork do TipOS com stack
// própria, que é exatamente o que o HotSpot espera (memória compartilhada).
// Cada thread ganha um bloco TLS novo: Thread::_thr_current é __thread.
// O handshake é o mesmo do os_linux: o filho marca INITIALIZED e espera
// o os::start_thread() pôr RUNNABLE.
// ---------------------------------------------------------------------------
extern "C" void* tipos_tls_new();

static void tipos_thread_native_entry(Thread* thread) {
  ::printf("cth: entry begin\n");
  thread->record_stack_base_and_size();
  ::printf("cth: entry stack ok\n");
  thread->initialize_thread_current();
  ::printf("cth: entry current ok\n");

  OSThread* osthread = thread->osthread();
  Monitor* sync = osthread->startThread_lock();
  osthread->set_thread_id(static_cast<intx>(os::current_thread_id()));

  {
    MutexLocker ml(sync, Mutex::_no_safepoint_check_flag);
    ::printf("cth: entry INITIALIZED\n");
    osthread->set_state(INITIALIZED);
    sync->notify_all();
    while (osthread->get_state() == INITIALIZED) {
      sync->wait_without_safepoint_check();
    }
    ::printf("cth: entry RUNNABLE\n");
  }
  thread->call_run();
}

bool os::create_thread(Thread* thread, ThreadType thr_type, size_t req_stack_size) {
  (void)thr_type;
  (void)req_stack_size;
  OSThread* osthread = new (std::nothrow) OSThread();
  if (osthread == nullptr) {
    return false;
  }
  osthread->set_state(ALLOCATED);
  thread->set_osthread(osthread);

  // Thread de verdade (2026-12-15): antes era fork e cada "thread" virava
  // um processo com memoria COPIADA e tgid proprio - o JVM nunca terminava
  // (threads parkeadas), o waitpid do pai nao voltava e monitores/mutexes
  // operavam em copias. CLONE_VM|CLONE_THREAD compartilha o espaco e o grupo.
  ::printf("cth: clone...\n");
  long pid = tipos_abi::clone_thread(0x100 /*VM*/ | 0x200 /*FS*/ | 0x400 /*FILES*/
                                         | 0x800 /*SIGHAND*/ | 0x10000 /*THREAD*/
                                         | 0x40000 /*SYSVSEM*/,
                                     nullptr, nullptr, nullptr, nullptr);
  if (pid == 0) {
    // Filho = nova thread. Bloco TLS próprio ANTES de qualquer %fs
    // (com CLONE_VM o %fs inicial é o do PAI: nada de printf antes).
    void* tp = tipos_tls_new();
    if (tp != nullptr) {
      tipos_abi::set_tls(tp);
    }
    ::printf("cth: child start tls=%p\n", tp);
    tipos_thread_native_entry(thread);
    tipos_abi::exit(0);
  }
  ::printf("cth: parent child=%ld\n", pid);
  if (pid < 0) {
    thread->set_osthread(nullptr);
    delete osthread;
    return false;
  }
  osthread->set_thread_id(pid);

  // Espera o filho chegar a INITIALIZED (ele só roda quando cedemos).
  Monitor* sync = osthread->startThread_lock();
  {
    MutexLocker ml(sync, Mutex::_no_safepoint_check_flag);
    ::printf("cth: parent wait\n");
    while (osthread->get_state() == ALLOCATED) {
      sync->wait_without_safepoint_check();
    }
    ::printf("cth: parent state=%d\n", (int)osthread->get_state());
  }
  return true;
}

void os::pd_start_thread(Thread* thread) {
  // os::start_thread (share) já pôs RUNNABLE; só avisa o filho.
  Monitor* sync = thread->osthread()->startThread_lock();
  MutexLocker ml(sync, Mutex::_no_safepoint_check_flag);
  sync->notify_all();
}

void os::free_thread(OSThread* osthread) { delete osthread; }

bool os::create_main_thread(JavaThread* thread) {
  OSThread* osthread = new (std::nothrow) OSThread();
  if (osthread == nullptr) return false;
  osthread->set_thread_id(static_cast<pid_t>(os::current_thread_id()));
  osthread->set_state(RUNNABLE);
  thread->set_osthread(osthread);
  // initialize_thread_current NÃO aqui: o Threads::create_vm chama logo
  // depois de set_as_starting_thread (o os_linux também não chama) -
  // chamar duas vezes dispara o assert "_thr_current == nullptr".
  return true;
}
