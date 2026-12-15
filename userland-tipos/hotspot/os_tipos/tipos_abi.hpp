#ifndef TIPOS_ABI_HPP
#define TIPOS_ABI_HPP

// TipOS :: ABI nativa (int 0x80) usada pela libc do port do HotSpot.
// Nada de camada Linux aqui: os números são os do kernel OvsbK
// (kernel/syscall.rs) e os argumentos vão em rdi/rsi/rdx/r10/r8/r9.
//
// **Caminho do Codigo:** `userland-tipos/hotspot/os_tipos/tipos_abi.hpp`

#include <stddef.h>
#include <stdint.h>

namespace tipos_abi {

enum : long {
  SYS_EXIT = 1,
  SYS_WRITE = 2,
  SYS_READ = 3,
  SYS_OPEN = 4,
  SYS_MMAP = 5,
  SYS_IOCTL = 6,
  SYS_CLOSE = 7,
  SYS_MUNMAP = 16,
  SYS_YIELD = 17,
  SYS_BRK = 19,
  SYS_WAITPID = 20,
  SYS_FORK = 21,
  SYS_EXECVE = 22,
  SYS_GETPID = 23,
  SYS_DUP2 = 28,
  SYS_PIPE = 29,
  SYS_LSEEK = 30,
  SYS_MEMINFO = 31,
  SYS_SIGACTION = 32,
  SYS_SIGRETURN = 33,
  SYS_FUTEX = 34,
  SYS_SET_TLS = 35,
  SYS_CLOCKGETTIME = 36,
  SYS_NANOSLEEP = 37,
  SYS_STAT = 38,
  SYS_FSTAT = 39,
  /// clone(flags, stack, ptid, tls, ctid): thread real com CLONE_VM.
  SYS_CLONE = 40,
  /// gettid(): pid da thread (getpid devolve o tgid do grupo).
  SYS_GETTID = 41,
};

static inline long syscall3(long n, long a, long b, long c) {
  long r;
  __asm__ __volatile__("int $0x80"
                       : "=a"(r)
                       : "a"(n), "D"(a), "S"(b), "d"(c)
                       : "rcx", "r11", "memory");
  return r;
}

static inline long syscall6(long n, long a, long b, long c, long d, long e,
                            long f) {
  long r;
  register long r10 __asm__("r10") = d;
  register long r8 __asm__("r8") = e;
  register long r9 __asm__("r9") = f;
  __asm__ __volatile__("int $0x80"
                       : "=a"(r)
                       : "a"(n), "D"(a), "S"(b), "d"(c), "r"(r10), "r"(r8),
                         "r"(r9)
                       : "rcx", "r11", "memory");
  return r;
}

static inline void yield() { syscall3(SYS_YIELD, 0, 0, 0); }

[[noreturn]] static inline void exit(int code) {
  syscall3(SYS_EXIT, code, 0, 0);
  for (;;) {
    __asm__ __volatile__("cli; hlt");
  }
}

static inline long write(int fd, const void* buf, size_t n) {
  return syscall3(SYS_WRITE, fd, (long)buf, (long)n);
}
static inline long read(int fd, void* buf, size_t n) {
  return syscall3(SYS_READ, fd, (long)buf, (long)n);
}
static inline long open(const char* path) {
  return syscall3(SYS_OPEN, (long)path, 0, 0);
}
static inline long close(int fd) { return syscall3(SYS_CLOSE, fd, 0, 0); }
static inline long lseek(int fd, long off, int whence) {
  return syscall3(SYS_LSEEK, fd, off, whence);
}
static inline long mmap(void* addr, size_t len, int prot, int flags, int fd,
                        long off) {
  return syscall6(SYS_MMAP, (long)addr, (long)len, prot, flags, fd, off);
}
static inline long munmap(void* addr, size_t len) {
  return syscall3(SYS_MUNMAP, (long)addr, (long)len, 0);
}
static inline long brk(void* addr) { return syscall3(SYS_BRK, (long)addr, 0, 0); }
static inline long getpid() { return syscall3(SYS_GETPID, 0, 0, 0); }
static inline long gettid() { return syscall3(SYS_GETTID, 0, 0, 0); }
/// Cria thread de verdade (memoria compartilhada). nullptr no stack =
/// stack nova da arena do kernel.
static inline long clone_thread(unsigned long flags, void* stack, int* ptid,
                                void* tls, int* ctid) {
  return syscall6(SYS_CLONE, (long)flags, (long)stack, (long)ptid,
                  (long)tls, (long)ctid, 0);
}
static inline long fork() { return syscall3(SYS_FORK, 0, 0, 0); }
static inline long waitpid(long pid, int* status) {
  return syscall3(SYS_WAITPID, pid, (long)status, 0);
}
static inline long futex(volatile void* addr, int op, uint32_t val,
                         const void* timeout) {
  return syscall6(SYS_FUTEX, (long)(uintptr_t)addr, op, val, (long)timeout, 0,
                  0);
}
static inline long set_tls(void* base) {
  return syscall3(SYS_SET_TLS, (long)base, 0, 0);
}
static inline long stat(const char* path, void* buf) {
  return syscall3(SYS_STAT, (long)path, (long)buf, 0);
}
static inline long fstat(int fd, void* buf) {
  return syscall3(SYS_FSTAT, (long)fd, (long)buf, 0);
}
static inline uint64_t clock_ns() {
  long ts[2] = {0, 0};
  syscall3(SYS_CLOCKGETTIME, 0, (long)ts, 0);
  return (uint64_t)ts[0] * 1000000000ULL + (uint64_t)ts[1];
}
static inline void sleep_ns(uint64_t ns) {
  long ts[2] = {(long)(ns / 1000000000ULL), (long)(ns % 1000000000ULL)};
  syscall3(SYS_NANOSLEEP, (long)ts, 0, 0);
}

// mmap(2) do Linux (a ABI nativa usa os mesmos valores).
enum : int {
  PROT_READ = 1,
  PROT_WRITE = 2,
  PROT_EXEC = 4,
  MAP_SHARED = 1,
  MAP_PRIVATE = 2,
  MAP_FIXED = 0x10,
  MAP_ANONYMOUS = 0x20,
};

} // namespace tipos_abi

#endif // TIPOS_ABI_HPP
