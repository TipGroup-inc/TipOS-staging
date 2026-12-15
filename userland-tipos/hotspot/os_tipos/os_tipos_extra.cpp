// TipOS :: os_tipos_extra.cpp - o resto da camada os do HotSpot que o
// link cobrou (funções de plataforma, stubs honestos e as que dá pra
// implementar de verdade sobre a ABI nativa).
//
// **Caminho do Codigo:** `userland-tipos/hotspot/os_tipos/os_tipos_extra.cpp`

#include "runtime/os.hpp"
#include "memory/allocation.hpp"
#include "utilities/globalDefinitions.hpp"
#include "runtime/thread.hpp"
#include "runtime/javaThread.hpp"
#include "runtime/osThread.hpp"
#include "runtime/arguments.hpp"
#include "utilities/ostream.hpp"

#include "tipos_abi.hpp"

// ---------------------------------------------------------------------------
// Processo / ambiente
// ---------------------------------------------------------------------------
int os::current_process_id() { return static_cast<int>(tipos_abi::getpid()); }

const char* os::get_temp_directory() { return "/tmp"; }
const char* os::get_current_directory(char* buf, size_t buflen) {
  if (buf != nullptr && buflen > 0) {
    buf[0] = '/';
    buf[1] = '\0';
  }
  return buf;
}
const char* os::file_separator() { return "/"; }
const char* os::line_separator() { return "\n"; }
const char* os::path_separator() { return ":"; }
char* os::native_path(char* path) { return path; }

size_t os::vm_min_address() { return 0x10000; }
bool os::have_special_privileges() { return true; }
bool os::is_primordial_thread() { return true; }

physical_memory_size_type os::physical_memory() { return 1024ULL * 1024 * 1024; }
bool os::available_memory(physical_memory_size_type& value) {
  value = 512ULL * 1024 * 1024;
  return true;
}
bool os::free_memory(physical_memory_size_type& value) {
  value = 256ULL * 1024 * 1024;
  return true;
}
size_t os::rss() { return 0; }
bool os::committed_in_range(address start, size_t size, address& committed_start,
                            size_t& committed_size) {
  committed_start = start;
  committed_size = size;
  return true;
}

double os::elapsed_process_cpu_time() {
  return static_cast<double>(os::javaTimeNanos()) / 1e9;
}

bool os::get_host_name(char* buf, size_t buflen) {
  const char* n = "tipos";
  size_t i = 0;
  while (n[i] && i + 1 < buflen) { buf[i] = n[i]; i++; }
  if (buflen) buf[i] = '\0';
  return true;
}

void os::javaTimeSystemUTC(jlong& seconds, jlong& nanos) {
  jlong ns = os::javaTimeNanos();
  seconds = ns / 1000000000;
  nanos = ns % 1000000000;
}

// Sem RTC: o "calendário" é o tempo desde o boot contado sobre 1970-01-01
// (basta pro strftime do nome do log e pra data de início da VM).
static void civil_from_days(long z, int* y, unsigned* m, unsigned* d) {
  z += 719468;
  const long era = (z >= 0 ? z : z - 146096) / 146097;
  const unsigned doe = (unsigned)(z - era * 146097);
  const unsigned yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
  const long yy = (long)yoe + era * 400;
  const unsigned doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
  const unsigned mp = (5 * doy + 2) / 153;
  *d = doy - (153 * mp + 2) / 5 + 1;
  *m = mp < 10 ? mp + 3 : mp - 9;
  *y = (int)(yy + (*m <= 2));
}

struct tm* os::localtime_pd(const time_t* clock, struct tm* res) {
  if (res == nullptr) return nullptr;
  long t = clock != nullptr ? (long)*clock : 0;
  long days = t / 86400;
  long rem = t % 86400;
  if (rem < 0) { rem += 86400; days--; }
  int y;
  unsigned m, d;
  civil_from_days(days, &y, &m, &d);
  for (size_t i = 0; i < sizeof(*res); i++) reinterpret_cast<char*>(res)[i] = 0;
  res->tm_sec = (int)(rem % 60);
  res->tm_min = (int)((rem / 60) % 60);
  res->tm_hour = (int)(rem / 3600);
  res->tm_mday = (int)d;
  res->tm_mon = (int)m - 1;
  res->tm_year = y - 1900;
  res->tm_wday = (int)(((days % 7) + 11) % 7); // 1970-01-01 era quinta
  return res;
}
struct tm* os::gmtime_pd(const time_t* clock, struct tm* res) { return os::localtime_pd(clock, res); }
char* os::local_time_string(char* buf, size_t buflen) {
  if (buf != nullptr && buflen) buf[0] = '\0';
  return buf;
}
bool os::getTimesSecs(double* process_real_time, double* process_user_time,
                      double* process_system_time) {
  (void)process_real_time; (void)process_user_time; (void)process_system_time;
  return false;
}

// ---------------------------------------------------------------------------
// Memória / mapeamento
// ---------------------------------------------------------------------------
char* os::pd_attempt_map_memory_to_file_at(char* addr, size_t bytes, int file_desc) {
  (void)addr; (void)bytes; (void)file_desc;
  return nullptr;
}
char* os::map_memory_to_file_aligned(size_t size, size_t alignment, int fd, MemTag mem_tag) {
  (void)alignment; (void)size; (void)fd; (void)mem_tag;
  return nullptr;
}
char* os::reserve_memory_aligned(size_t size, size_t alignment, MemTag mem_tag, bool executable) {
  // Metaspace exige o base alinhado a MAX_CHUNK_BYTE_SIZE (ele calcula os
  // chunks a partir do base). Reserva size+alignment e devolve o pedaço
  // alinhado. A sobra fica reservada (o nosso munmap só libera o bloco
  // inteiro pelo endereço base) - é um vazamento pequeno por nó, mas
  // correto, hihi~ (antes ignorávamos o alignment e o chunk caía ANTES
  // do base do nó -> BitMap com índice gigante -> #GP)
  (void)mem_tag;
  if (alignment == 0) {
    return os::pd_reserve_memory(size, executable);
  }
  char* p = os::pd_reserve_memory(size + alignment, executable);
  if (p == nullptr) {
    return nullptr;
  }
  uintptr_t a = (reinterpret_cast<uintptr_t>(p) + alignment - 1) & ~(uintptr_t)(alignment - 1);
  return reinterpret_cast<char*>(a);
}
char* os::pd_reserve_memory_special(size_t size, size_t alignment, size_t page_size,
                                    char* req_addr, bool executable) {
  (void)size; (void)alignment; (void)page_size; (void)req_addr; (void)executable;
  return nullptr;
}
bool os::pd_release_memory_special(char* addr, size_t bytes) { (void)addr; (void)bytes; return true; }
bool os::can_commit_large_page_memory() { return false; }
void os::large_page_init() {}
size_t os::large_page_size() { return 0; }
void os::pd_disclaim_memory(char* addr, size_t bytes) { (void)addr; (void)bytes; }
size_t os::pd_pretouch_memory(void* first, void* last, size_t page_size) {
  (void)first; (void)last; (void)page_size;
  return 0;
}
void os::pd_realign_memory(char* addr, size_t bytes, size_t alignment_hint) {
  (void)addr; (void)bytes; (void)alignment_hint;
}
void os::pd_commit_memory_or_exit(char* addr, size_t bytes, bool executable,
                                 const char* mesg) {
  (void)addr; (void)bytes; (void)executable; (void)mesg;
}
void os::pd_commit_memory_or_exit(char* addr, size_t size, size_t alignment_hint,
                                 bool executable, const char* mesg) {
  (void)addr; (void)size; (void)alignment_hint; (void)executable; (void)mesg;
}
bool os::pd_create_stack_guard_pages(char* addr, size_t bytes) { (void)addr; (void)bytes; return true; }
bool os::remove_stack_guard_pages(char* addr, size_t bytes) { (void)addr; (void)bytes; return true; }
bool os::uses_stack_guard_pages() { return false; }
bool os::must_commit_stack_guard_pages() { return false; }
bool os::zero_page_read_protected() { return true; }
void os::map_stack_shadow_pages(address sp) { (void)sp; }
bool os::protect_memory(char* addr, size_t bytes, ProtType prot, bool is_committed) {
  (void)addr; (void)bytes; (void)prot; (void)is_committed;
  return true; // mprotect é no-op no TipOS
}
bool os::guard_memory(char* addr, size_t bytes) { return os::protect_memory(addr, bytes, MEM_PROT_NONE, true); }
bool os::unguard_memory(char* addr, size_t bytes) { return os::protect_memory(addr, bytes, MEM_PROT_RW, true); }
bool os::supports_map_sync() { return false; }
bool os::can_trim_native_heap() { return false; }
bool os::trim_native_heap(size_change_t* rss_change) { (void)rss_change; return false; }
int os::create_file_for_heap(const char* dir) { (void)dir; return -1; }
int os::compare_file_modified_times(const char* f1, const char* f2) { (void)f1; (void)f2; return -1; }

// ---------------------------------------------------------------------------
// NUMA: não existe (single-core, uma memória só)
// ---------------------------------------------------------------------------
size_t os::numa_get_groups_num() { return 1; }
size_t os::numa_get_leaf_groups(uint* ids, size_t size) {
  if (size > 0 && ids != nullptr) ids[0] = 0;
  return 1;
}
int os::numa_get_group_id() { return 0; }
int os::numa_get_group_id_for_address(const void* address) { (void)address; return 0; }
bool os::numa_get_group_ids_for_range(const void** addresses, int* lgrp_ids, size_t count) {
  (void)addresses;
  for (size_t i = 0; i < count; i++) lgrp_ids[i] = 0;
  return true;
}
void os::numa_make_global(char* addr, size_t bytes) { (void)addr; (void)bytes; }
void os::numa_make_local(char* addr, size_t bytes, int lgrp_hint) { (void)addr; (void)bytes; (void)lgrp_hint; }

// ---------------------------------------------------------------------------
// dll / símbolos
// ---------------------------------------------------------------------------
// Bibliotecas "embutidas": no link estático o java.base já está dentro do
// libjvm, então o dll_load devolve um handle simbólico e o dll_lookup acha
// o símbolo por nome (mesma ideia do BataraOS).
extern "C" {
void JIMAGE_Open();
void JIMAGE_Close();
void JIMAGE_FindResource();
void JIMAGE_GetResource();
void ZIP_Open();
void ZIP_Close();
void ZIP_FindEntry();
void ZIP_FreeEntry();
void ZIP_ReadEntry();
void ZIP_CRC32();
void ZIP_GZip_Fully();
void ZIP_GZip_InitParams();
void ZIP_InflateFully();
void JDK_Canonicalize();
}

// Tabela estatica dos nativos JNI (scripts/gen-jni-native-table.py): no
// link freestanding nao ha dlsym, entao o "process handle" padrao resolve
// por ela.
extern "C" {
struct TiposJniNative { const char* name; void* fn; };
extern const TiposJniNative tipos_jni_natives[];
extern const unsigned long tipos_jni_natives_count;
}

void* os::dll_load(const char* name, char* ebuf, int ebuflen) {
  if (ebuf != nullptr && ebuflen > 0) ebuf[0] = '\0';
  // dll_load(NULL) = handle do processo principal (executavel).
  if (name == nullptr) return reinterpret_cast<void*>(3);
  if (strstr(name, "libjimage")) return reinterpret_cast<void*>(1);
  if (strstr(name, "libzip")) return reinterpret_cast<void*>(2);
  if (strstr(name, "libjava")) return reinterpret_cast<void*>(3);
  if (strstr(name, "syslookup")) return reinterpret_cast<void*>(3);
  return nullptr;
}
void os::dll_unload(void* lib) { (void)lib; }
void* os::lookup_function(const char* name) {
  if (name != nullptr && strcmp(name, "JDK_Canonicalize") == 0) {
    return reinterpret_cast<void*>(JDK_Canonicalize);
  }
  return nullptr;
}
extern "C" void* dlsym(void* handle, const char* name) { return os::dll_lookup(handle, name); }
extern "C" void* dlopen(const char* name, int flags) {
  (void)flags;
  return os::dll_load(name, nullptr, 0);
}
void* os::dll_lookup(void* handle, const char* name) {
  if (handle == reinterpret_cast<void*>(1)) {
    if (strcmp(name, "JIMAGE_Open") == 0) return reinterpret_cast<void*>(JIMAGE_Open);
    if (strcmp(name, "JIMAGE_Close") == 0) return reinterpret_cast<void*>(JIMAGE_Close);
    if (strcmp(name, "JIMAGE_FindResource") == 0) return reinterpret_cast<void*>(JIMAGE_FindResource);
    if (strcmp(name, "JIMAGE_GetResource") == 0) return reinterpret_cast<void*>(JIMAGE_GetResource);
  }
  if (handle == reinterpret_cast<void*>(2)) {
    if (strcmp(name, "ZIP_Open") == 0) return reinterpret_cast<void*>(ZIP_Open);
    if (strcmp(name, "ZIP_Close") == 0) return reinterpret_cast<void*>(ZIP_Close);
    if (strcmp(name, "ZIP_FindEntry") == 0) return reinterpret_cast<void*>(ZIP_FindEntry);
    if (strcmp(name, "ZIP_FreeEntry") == 0) return reinterpret_cast<void*>(ZIP_FreeEntry);
    if (strcmp(name, "ZIP_ReadEntry") == 0) return reinterpret_cast<void*>(ZIP_ReadEntry);
    if (strcmp(name, "ZIP_CRC32") == 0) return reinterpret_cast<void*>(ZIP_CRC32);
    if (strcmp(name, "ZIP_GZip_Fully") == 0) return reinterpret_cast<void*>(ZIP_GZip_Fully);
    if (strcmp(name, "ZIP_GZip_InitParams") == 0) return reinterpret_cast<void*>(ZIP_GZip_InitParams);
    if (strcmp(name, "ZIP_InflateFully") == 0) return reinterpret_cast<void*>(ZIP_InflateFully);
  }
  if (handle == reinterpret_cast<void*>(3)) {
    for (unsigned long i = 0; i < tipos_jni_natives_count; i++) {
      if (strcmp(name, tipos_jni_natives[i].name) == 0) {
        return tipos_jni_natives[i].fn;
      }
    }
    return os::lookup_function(name);
  }
  return nullptr;
}
void os::print_dll_info(outputStream* st) { st->print_cr("  (sem dlls no TipOS)"); }
bool os::dll_address_to_library_name(address addr, char* buf, int buflen, int* offset) {
  (void)addr;
  if (buf != nullptr && buflen > 0) buf[0] = '\0';
  if (offset != nullptr) *offset = -1;
  return false;
}
bool os::dll_address_to_function_name(address addr, char* buf, int buflen, int* offset, bool demangle) {
  (void)addr; (void)demangle;
  if (buf != nullptr && buflen > 0) buf[0] = '\0';
  if (offset != nullptr) *offset = -1;
  return false;
}
void os::jvm_path(char* buf, jint buflen) {
  const char* p = "/bin/libjvm";
  jint i = 0;
  while (p[i] && i + 1 < buflen) { buf[i] = p[i]; i++; }
  if (buflen) buf[i] = '\0';
}
bool os::find(address pc, outputStream* st) { (void)pc; (void)st; return false; }
void os::prepare_native_symbols() {}

// ---------------------------------------------------------------------------
// Prioridade / threads
// ---------------------------------------------------------------------------
OSReturn os::set_native_priority(Thread* thread, int native_prio) {
  (void)thread; (void)native_prio;
  return OS_OK;
}
OSReturn os::get_native_priority(const Thread* const thread, int* priority_ptr) {
  (void)thread;
  if (priority_ptr != nullptr) *priority_ptr = 0;
  return OS_OK;
}
void os::set_native_thread_name(const char* name) { (void)name; }
bool os::create_attached_thread(JavaThread* thread) { (void)thread; return false; }
void os::os_exception_wrapper(java_call_t f, JavaValue* value, const methodHandle& method,
                             JavaCallArguments* args, JavaThread* thread) {
  f(value, method, args, thread);
}

// ---------------------------------------------------------------------------
// Sinais
// ---------------------------------------------------------------------------
bool os::signal_thread(Thread* thread, int sig, const char* reason) {
  (void)thread; (void)sig; (void)reason;
  return false;
}
void os::signal_notify(int signal_number) { (void)signal_number; }
int os::signal_wait() { return 0; }
int os::sigexitnum_pd() { return 0; }
void os::print_siginfo(outputStream* st, const void* siginfo) { (void)st; (void)siginfo; }
const char* os::exception_name(int exception_code, char* buf, size_t buflen) {
  (void)exception_code;
  if (buf != nullptr && buflen) buf[0] = '\0';
  return "signal";
}
int os::get_signal_number(const char* signal_name) { (void)signal_name; return -1; }
bool os::signal_sent_by_kill(const void* siginfo) { (void)siginfo; return false; }
void os::print_signal_handlers(outputStream* st, char* buf, size_t buflen) {
  (void)buf; (void)buflen;
  st->print_cr("  (handlers de sinal do TipOS no kernel)");
}
bool os::start_debugging(char* buf, int buflen) {
  if (buf != nullptr && buflen > 0) buf[0] = '\0';
  return false;
}

// Tamanho mínimo de stack que o HotSpot aceita criar (membro estático).
size_t os::_os_min_stack_allowed = 64 * K;

// ---------------------------------------------------------------------------
// Miscelânea
// ---------------------------------------------------------------------------
void os::breakpoint() {}
void os::naked_yield() { tipos_abi::yield(); }
bool os::message_box(const char* title, const char* message) {
  (void)title;
  (void)message;
  return false;
}
void os::wait_for_keypress_at_exit() {}
void os::shutdown() {}
void* os::get_default_process_handle() { return reinterpret_cast<void*>(3); }
int os::fork_and_exec(const char* cmd) { (void)cmd; return -1; }
int os::loadavg(double loadavg[], int nelem) {
  (void)loadavg; (void)nelem;
  return -1;
}
void os::run_periodic_checks(outputStream* st) { (void)st; }
void os::print_active_locale(outputStream* st) { st->print_cr("  C"); }
void os::print_memory_mappings(char* addr, size_t bytes, outputStream* st) {
  (void)addr; (void)bytes; (void)st;
}
void os::print_memory_info(outputStream* st) { st->print_cr("  TipOS: arena anonima + initramfs"); }
void os::print_os_info(outputStream* st) { st->print_cr("TipOS (kernel Rust OvsbK)"); }
void os::print_user_info(outputStream* st) { st->print_cr("  user: root"); }
void os::get_summary_os_info(char* buf, size_t buflen) {
  const char* s = "TipOS";
  size_t i = 0;
  while (s[i] && i + 1 < buflen) { buf[i] = s[i]; i++; }
  if (buflen) buf[i] = '\0';
}
void os::get_summary_cpu_info(char* buf, size_t buflen) {
  const char* s = "x86_64 single-core";
  size_t i = 0;
  while (s[i] && i + 1 < buflen) { buf[i] = s[i]; i++; }
  if (buflen) buf[i] = '\0';
}

// stdio/arquivo: delega pra libc do TipOS (tipos_libc).
int os::open(const char* path, int oflag, int mode) {
  (void)oflag; (void)mode;
  return static_cast<int>(tipos_abi::open(path));
}
int os::stat(const char* path, struct stat* sbuf) { return ::stat(path, sbuf); }
int os::fseek(FILE* file, int64_t offset, int whence) { return ::fseek(file, static_cast<long>(offset), whence); }
int64_t os::ftell(FILE* file) { return ::ftell(file); }
FILE* os::fdopen(int fd, const char* mode) { return ::fdopen(fd, mode); }
int os::get_fileno(FILE* fp) { return ::fileno(fp); }
void os::flockfile(FILE* fp) { ::flockfile(fp); }
void os::funlockfile(FILE* fp) { ::funlockfile(fp); }
int os::ftruncate(int fd, jlong length) { return ::ftruncate(fd, static_cast<off_t>(length)); }
DIR* os::opendir(const char* dirname) { return ::opendir(dirname); }
int os::closedir(DIR* dirp) { return ::closedir(dirp); }
void os::_exit(int status) { tipos_abi::exit(status); }

char* os::map_memory_to_file(char* base, size_t size, int fd) {
  (void)base; (void)size; (void)fd;
  return nullptr;
}
bool os::address_is_in_vm(address addr) { (void)addr; return false; }
int os::get_native_stack(address* stack, int size, int toSkip) {
  (void)stack; (void)size; (void)toSkip;
  return 0;
}

// Microcódigo: o os_cpu do Linux lê o MSR IA32_BIOS_SIGN_ID (rdmsr é
// privilegiado: #GP no ring 3). Sem acesso a MSR no TipOS, devolve 0.
juint os::cpu_microcode_revision() { return 0; }

// Tabela de prioridade Java -> OS (single-core, sem prioridades reais).
int os::java_to_os_priority[CriticalPriority + 1] = {0};

// Algumas os:: são `inline static` SEM corpo no os.hpp do HotSpot (o
// linux_x86 as define num header). Como a declaração já as torna inline,
// uma definição normal não gera símbolo forte; aqui elas saem como alias
// de asm com o nome mangled exato, kyun~
extern "C" {
__attribute__((used)) bool tipos_uses_stack_guard_pages() { return false; }
bool tipos_zero_page_read_protected() { return true; }
bool tipos_must_commit_stack_guard_pages() { return false; }
__attribute__((used)) void tipos_map_stack_shadow_pages(unsigned char* sp) { (void)sp; }
}
asm(".globl _ZN2os21uses_stack_guard_pagesEv\n"
    ".set _ZN2os21uses_stack_guard_pagesEv, tipos_uses_stack_guard_pages");
// stackOverflow.cpp referencia a variante 22 (mesma função, outro ponto de
// emissão do inline).
asm(".globl _ZN2os22uses_stack_guard_pagesEv\n"
    ".set _ZN2os22uses_stack_guard_pagesEv, tipos_uses_stack_guard_pages");
asm(".globl _ZN2os24zero_page_read_protectedEv\n"
    ".set _ZN2os24zero_page_read_protectedEv, tipos_zero_page_read_protected");
asm(".globl _ZN2os29must_commit_stack_guard_pagesEv\n"
    ".set _ZN2os29must_commit_stack_guard_pagesEv, tipos_must_commit_stack_guard_pages");
asm(".globl _ZN2os22map_stack_shadow_pagesEPh\n"
    ".set _ZN2os22map_stack_shadow_pagesEPh, tipos_map_stack_shadow_pages");

// ---------------------------------------------------------------------------
// Stubs que só o link fastdebug cobra (códigos de debug do HotSpot e rede
// que o bring-up ainda não usa)
// ---------------------------------------------------------------------------
extern "C" int fegetround(void) { return 0; } // FE_TONEAREST
void srand(unsigned) {}
extern "C" unsigned long pthread_self(void) { return (unsigned long)tipos_abi::gettid(); }
extern "C" int pthread_kill(unsigned long, int) { return 0; }

extern "C" int socket(int, int, int) { return -1; }
extern "C" int getaddrinfo(const char*, const char*, const struct addrinfo*, struct addrinfo**) { return -1; }
extern "C" void freeaddrinfo(struct addrinfo*) {}
extern "C" const char* gai_strerror(int) { return "gai error"; }

ssize_t os::recv(int fd, char* buf, size_t nBytes, uint flags) {
  (void)fd; (void)buf; (void)nBytes; (void)flags;
  return -1;
}
ssize_t os::send(int fd, char* buf, size_t nBytes, uint flags) {
  return os::raw_send(fd, buf, nBytes, flags);
}
ssize_t os::raw_send(int fd, char* buf, size_t nBytes, uint flags) {
  (void)fd; (void)buf; (void)nBytes; (void)flags;
  return -1;
}
ssize_t os::connect(int fd, struct sockaddr* him, socklen_t len) {
  (void)fd; (void)him; (void)len;
  return -1;
}
int os::socket_close(int fd) { (void)fd; return 0; }
