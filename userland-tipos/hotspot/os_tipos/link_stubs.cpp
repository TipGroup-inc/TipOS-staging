// TipOS :: link_stubs.cpp - símbolos que o HotSpot pede no link e que não
// têm implementação de plataforma nossa ainda. Stubs honestos (documentados),
// no espírito do link_stubs do BataraOS.
//
// **Caminho do Codigo:** `userland-tipos/hotspot/os_tipos/link_stubs.cpp`

#include "runtime/os.hpp"
#include "runtime/thread.hpp"
#include "runtime/threadLocalStorage.hpp"
#include "memory/allocation.hpp"
#include "utilities/globalDefinitions.hpp"
#include "utilities/decoder.hpp"
#include "utilities/decoder_elf.hpp"
#include "utilities/vmError.hpp"
#include "services/attachListener.hpp"
#include "runtime/perfMemory.hpp"
#include "utilities/ostream.hpp"

// ---------------------------------------------------------------------------
// ThreadLocalStorage
//
// TODO(TLS real): o HotSpot guarda Thread::_thr_current em __thread (FS-relative)
// e o TipOS precisa de um bloco TLS por thread + set_tls no início. Enquanto
// isso não existe, estes stubs (e o acesso inline do HotSpot) não funcionariam
// em runtime - o link é que fecha.
// ---------------------------------------------------------------------------
// __thread (TLS por thread): um global comum faria a thread filha herdar
// o Thread do pai no fork e o assert "already initialized" disparava.
static __thread Thread* g_stub_thr_current = nullptr;

void ThreadLocalStorage::init() {}
bool ThreadLocalStorage::is_initialized() { return true; }
Thread* ThreadLocalStorage::thread() { return g_stub_thr_current; }
void ThreadLocalStorage::set_thread(Thread* thread) { g_stub_thr_current = thread; }

// ---------------------------------------------------------------------------
// PerfMemory: sem /proc e sem attach no TipOS por enquanto
// ---------------------------------------------------------------------------
void PerfMemory::create_memory_region(size_t sizep) { (void)sizep; }
void PerfMemory::delete_memory_region() {}
void PerfMemory::attach(int vmid, char** addrp, size_t* size, JavaThread* thread) {
  (void)vmid; (void)thread;
  if (addrp) *addrp = nullptr;
  if (size) *size = 0;
}
void PerfMemory::detach(char* addr, size_t bytes) { (void)addr; (void)bytes; }

// ---------------------------------------------------------------------------
// AttachListener: sem /tmp socket nem attach remoto no bring-up
// ---------------------------------------------------------------------------
void AttachListener::vm_start() {}
bool AttachListener::init_at_startup() { return false; }
bool AttachListener::is_init_trigger() { return false; }
bool AttachListener::check_socket_file() { return false; }
AttachOperation* AttachListener::dequeue() { return nullptr; }
int AttachListener::pd_init() { return -1; }
void AttachListener::pd_detachall() {}
void AttachListener::pd_data_dump() {}

// ---------------------------------------------------------------------------
// ElfDecoder: sem leitura de símbolos do ELF por enquanto
// ---------------------------------------------------------------------------
bool ElfDecoder::demangle(const char* symbol, char* buf, int buflen) {
  (void)symbol;
  if (buf != nullptr && buflen > 0) buf[0] = '\0';
  return false;
}

// ---------------------------------------------------------------------------
// VMError: o report de crash completo (ucontext/sinais) ainda não existe
// ---------------------------------------------------------------------------
void VMError::reporting_started() {}
void VMError::interrupt_reporting_thread() {}
void VMError::install_secondary_signal_handler() {}
void VMError::check_failing_cds_access(outputStream* st, const void* siginfo) {
  (void)st; (void)siginfo;
}

// ---------------------------------------------------------------------------
// Operadores globais de new/delete (o libjvm não usa libstdc++)
// ---------------------------------------------------------------------------
#include <new>

void* operator new(size_t n) {
  void* p = malloc(n ? n : 1);
  if (p == nullptr) abort();
  return p;
}
void* operator new[](size_t n) { return operator new(n); }
void* operator new(size_t n, const std::nothrow_t&) noexcept { return malloc(n ? n : 1); }
void* operator new[](size_t n, const std::nothrow_t&) noexcept { return malloc(n ? n : 1); }
void operator delete(void* p) noexcept { free(p); }
void operator delete[](void* p) noexcept { free(p); }
void operator delete(void* p, size_t) noexcept { free(p); }
void operator delete[](void* p, size_t) noexcept { free(p); }
void operator delete(void* p, const std::nothrow_t&) noexcept { free(p); }
void operator delete[](void* p, const std::nothrow_t&) noexcept { free(p); }

// A árvore jdk26u compartilhada tem instrumentação de debug do BataraOS
// em alguns fontes (imageFile.cpp etc.) que chama batara_uart. Stub pra
// não quebrar o link; o ideal é uma árvore limpa pro TipOS.
extern "C" void batara_uart(const char*) {}
