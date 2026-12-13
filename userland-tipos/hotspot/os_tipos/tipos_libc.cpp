// TipOS :: tipos_libc - o mínimo de libc que o HotSpot usa, sobre a ABI
// nativa do TipOS (int 0x80). Nada de camada Linux, nada de libc do host
// em runtime: os headers hosted só fornecem declarações/constantes.
//
// **Caminho do Codigo:** `userland-tipos/hotspot/os_tipos/tipos_libc.cpp`

#include <stdarg.h>
#include <stddef.h>
#include <stdint.h>
#include <string.h>

#include "tipos_abi.hpp"

// ---------------------------------------------------------------------------
// Memória
// ---------------------------------------------------------------------------
namespace {
char* g_heap_cur = nullptr;
char* g_heap_end = nullptr;

constexpr size_t CHUNK = 1024 * 1024;

void* heap_grow(size_t need) {
  if (g_heap_cur == nullptr) {
    g_heap_cur = reinterpret_cast<char*>(tipos_abi::brk(nullptr));
    g_heap_end = g_heap_cur;
  }
  size_t grow = (need + CHUNK - 1) & ~(CHUNK - 1);
  char* want = g_heap_end + grow;
  long got = tipos_abi::brk(want);
  if (got <= 0 || reinterpret_cast<char*>(got) < want) {
    return nullptr; // brk recusou (teto do processo)
  }
  g_heap_end = want;
  return g_heap_cur;
}
} // namespace

extern "C" void* malloc(size_t n) {
  n = (n + 15) & ~size_t(15);
  if (n == 0) n = 16;
  if (g_heap_cur == nullptr || g_heap_cur + n > g_heap_end) {
    if (heap_grow(n) == nullptr) return nullptr;
  }
  void* p = g_heap_cur;
  g_heap_cur += n;
  return p;
}

// Bring-up: sem free (bump). O HotSpot usa os::malloc/mmap; a arena do
// kernel é quem devolve no exit do processo.
extern "C" void free(void*) {}

extern "C" void* calloc(size_t a, size_t b) {
  size_t n = a * b;
  void* p = malloc(n);
  if (p != nullptr) memset(p, 0, n);
  return p;
}

extern "C" void* realloc(void* old, size_t n) {
  void* p = malloc(n);
  if (p != nullptr && old != nullptr) memcpy(p, old, n); // pode copiar a mais
  return p;
}

// ---------------------------------------------------------------------------
// Strings e memória bruta
// ---------------------------------------------------------------------------
extern "C" void* memcpy(void* d, const void* s, size_t n) {
  unsigned char* dd = static_cast<unsigned char*>(d);
  const unsigned char* ss = static_cast<const unsigned char*>(s);
  for (size_t i = 0; i < n; i++) dd[i] = ss[i];
  return d;
}
extern "C" void* memmove(void* d, const void* s, size_t n) {
  unsigned char* dd = static_cast<unsigned char*>(d);
  const unsigned char* ss = static_cast<const unsigned char*>(s);
  if (dd < ss) {
    for (size_t i = 0; i < n; i++) dd[i] = ss[i];
  } else {
    while (n--) dd[n] = ss[n];
  }
  return d;
}
extern "C" void* memset(void* d, int c, size_t n) {
  unsigned char* dd = static_cast<unsigned char*>(d);
  for (size_t i = 0; i < n; i++) dd[i] = static_cast<unsigned char>(c);
  return d;
}
extern "C" int memcmp(const void* a, const void* b, size_t n) {
  const unsigned char* x = static_cast<const unsigned char*>(a);
  const unsigned char* y = static_cast<const unsigned char*>(b);
  for (size_t i = 0; i < n; i++) {
    if (x[i] != y[i]) return x[i] < y[i] ? -1 : 1;
  }
  return 0;
}
extern "C" size_t strlen(const char* s) {
  size_t n = 0;
  while (s[n]) n++;
  return n;
}
extern "C" int strcmp(const char* a, const char* b) {
  while (*a && *a == *b) { a++; b++; }
  return (unsigned char)*a - (unsigned char)*b;
}
extern "C" int strncmp(const char* a, const char* b, size_t n) {
  while (n && *a && *a == *b) { a++; b++; n--; }
  return n ? (unsigned char)*a - (unsigned char)*b : 0;
}
extern "C" char* strcpy(char* d, const char* s) {
  char* r = d;
  while ((*d++ = *s++)) {}
  return r;
}
extern "C" char* strncpy(char* d, const char* s, size_t n) {
  size_t i = 0;
  for (; i < n && s[i]; i++) d[i] = s[i];
  for (; i < n; i++) d[i] = 0;
  return d;
}
extern "C" char* strcat(char* d, const char* s) {
  char* r = d;
  while (*d) d++;
  while ((*d++ = *s++)) {}
  return r;
}
extern "C" char* strncat(char* d, const char* s, size_t n) {
  char* r = d;
  while (*d) d++;
  while (n-- && *s) *d++ = *s++;
  *d = 0;
  return r;
}
extern "C" char* strdup(const char* s) {
  size_t n = strlen(s) + 1;
  char* p = static_cast<char*>(malloc(n));
  if (p) memcpy(p, s, n);
  return p;
}
extern "C" size_t strspn(const char* s, const char* a) {
  size_t n = 0;
  while (s[n] && strchr(a, s[n])) n++;
  return n;
}
extern "C" size_t strcspn(const char* s, const char* r) {
  size_t n = 0;
  while (s[n] && !strchr(r, s[n])) n++;
  return n;
}
extern "C" int strcasecmp(const char* a, const char* b) {
  while (*a && *b) {
    int ca = *a, cb = *b;
    if (ca >= 'A' && ca <= 'Z') ca += 32;
    if (cb >= 'A' && cb <= 'Z') cb += 32;
    if (ca != cb) return ca - cb;
    a++; b++;
  }
  return (unsigned char)*a - (unsigned char)*b;
}
extern "C" int strncasecmp(const char* a, const char* b, size_t n) {
  while (n && *a && *b) {
    int ca = *a, cb = *b;
    if (ca >= 'A' && ca <= 'Z') ca += 32;
    if (cb >= 'A' && cb <= 'Z') cb += 32;
    if (ca != cb) return ca - cb;
    a++; b++; n--;
  }
  return n ? (unsigned char)*a - (unsigned char)*b : 0;
}

// ---------------------------------------------------------------------------
// errno / saída / fmt mínimo
// ---------------------------------------------------------------------------
extern "C" int* __errno_location() {
  static int e;
  return &e;
}

namespace {
char g_out_buf[512];
size_t g_out_n = 0;

void out_flush() {
  if (g_out_n) {
    tipos_abi::write(1, g_out_buf, g_out_n);
    g_out_n = 0;
  }
}
void out_char(char c) {
  if (g_out_n == sizeof(g_out_buf)) out_flush();
  g_out_buf[g_out_n++] = c;
}
void out_str(const char* s) { while (*s) out_char(*s++); }
void out_num(uint64_t v, int base, int width, char pad) {
  char b[24];
  int i = 24;
  if (v == 0) b[--i] = '0';
  while (v) {
    int d = (int)(v % base);
    b[--i] = (char)(d < 10 ? '0' + d : 'a' + d - 10);
    v /= base;
  }
  while (width > 0 && 24 - i < width) { b[--i] = pad; width--; }
  while (i < 24) out_char(b[i++]);
}

const char* fmt_v(char* out, size_t cap, const char* fmt, va_list ap) {
  size_t n = 0;
  auto put = [&](char c) { if (n + 1 < cap) out[n++] = c; };
  for (; *fmt; fmt++) {
    if (*fmt != '%') { put(*fmt); continue; }
    fmt++;
    if (*fmt == '%') { put('%'); continue; }
    char pad = ' ';
    bool left = false;
    int width = 0;
    int prec = -1; // precisão (%.5x etc.); -1 = não especificada
    for (;;) {
      if (*fmt == '0') { pad = '0'; fmt++; }
      else if (*fmt == '-') { left = true; fmt++; }
      else if (*fmt == '+' || *fmt == ' ' || *fmt == '#') { fmt++; }
      else break;
    }
    if (*fmt == '*') { width = va_arg(ap, int); if (width < 0) { left = true; width = -width; } fmt++; }
    else while (*fmt >= '0' && *fmt <= '9') { width = width * 10 + (*fmt++ - '0'); }
    if (*fmt == '.') {
      fmt++;
      prec = 0;
      if (*fmt == '*') { prec = va_arg(ap, int); fmt++; }
      else while (*fmt >= '0' && *fmt <= '9') { prec = prec * 10 + (*fmt++ - '0'); }
    }
    // Modificadores de tamanho: h/hh ficam int (promovido);
    // l/ll/z/j/t viram long (8 bytes).
    int len = 0;
    while (*fmt == 'h' || *fmt == 'l' || *fmt == 'z' || *fmt == 'j' || *fmt == 't') {
      if (*fmt == 'l') len++;
      else if (*fmt == 'z' || *fmt == 'j' || *fmt == 't') len = 1;
      fmt++;
    }
    switch (*fmt) {
      case 's': {
        const char* s = va_arg(ap, const char*);
        if (!s) s = "(null)";
        int slen = 0;
        while (s[slen] && (prec < 0 || slen < prec)) slen++;
        if (!left) while (width > slen) { put(' '); width--; }
        for (int j = 0; j < slen; j++) put(s[j]);
        if (left) while (width > slen) { put(' '); width--; }
        break;
      }
      case 'c': put((char)va_arg(ap, int)); break;
      case 'd': case 'i': {
        long v = len ? va_arg(ap, long) : (long)va_arg(ap, int);
        bool neg = v < 0;
        uint64_t uv = neg ? (uint64_t)(-(v + 1)) + 1 : (uint64_t)v;
        char b[24]; int i = 24;
        if (uv == 0 && prec != 0) b[--i] = '0';
        while (uv) { b[--i] = (char)('0' + uv % 10); uv /= 10; }
        int ndig = 24 - i;
        int zeros = (prec > ndig) ? prec - ndig : 0;
        int total = ndig + zeros + (neg ? 1 : 0);
        if (!left) while (width > total) { put(pad); width--; }
        if (neg) put('-');
        while (zeros-- > 0) put('0');
        while (i < 24) put(b[i++]);
        if (left) while (width > total) { put(' '); width--; }
        break;
      }
      case 'u': case 'x': case 'X': case 'o': case 'p': {
        uint64_t v;
        if (*fmt == 'p') v = (uint64_t)(uintptr_t)va_arg(ap, void*);
        else v = len ? va_arg(ap, unsigned long) : (uint64_t)va_arg(ap, unsigned int);
        int base = (*fmt == 'u') ? 10 : (*fmt == 'o') ? 8 : 16;
        char b[24]; int i = 24;
        if (v == 0 && prec != 0) b[--i] = '0';
        while (v) { int d = (int)(v % base); b[--i] = (char)(d < 10 ? '0' + d : 'a' + d - 10); v /= base; }
        int ndig = 24 - i;
        int zeros = (prec > ndig) ? prec - ndig : 0;
        int pre = (*fmt == 'p') ? 2 : 0;
        int total = ndig + zeros + pre;
        if (!left) while (width > total) { put(pad); width--; }
        if (pre) { put('0'); put('x'); }
        while (zeros-- > 0) put('0');
        while (i < 24) put(b[i++]);
        if (left) while (width > total) { put(' '); width--; }
        break;
      }
      default: put('%'); if (*fmt) put(*fmt); break;
    }
  }
  if (cap) out[n < cap ? n : cap - 1] = 0;
  return out;
}
} // namespace

// Núcleo com nome próprio: os headers fortificados do host transformam
// vprintf/vsnprintf em funcoes inline que chamam __vfprintf_chk etc. Se a
// nossa __vfprintf_chk chamasse vprintf, o compilador veria recursao
// infinita e otimizaria pra um loop (jmp .) - foi exatamente o bug que
// travou o _start da JVM, baka~ >_<
extern "C" int tipos_vsnprintf(char* out, size_t cap, const char* fmt, va_list ap) {
  fmt_v(out, cap, fmt, ap);
  return (int)strlen(out);
}
extern "C" int tipos_vprintf(const char* fmt, va_list ap) {
  char b[512];
  int r = tipos_vsnprintf(b, sizeof(b), fmt, ap);
  out_str(b);
  out_flush();
  return r;
}

extern "C" int vsnprintf(char* out, size_t cap, const char* fmt, va_list ap) {
  return tipos_vsnprintf(out, cap, fmt, ap);
}
extern "C" int snprintf(char* out, size_t cap, const char* fmt, ...) {
  va_list ap;
  va_start(ap, fmt);
  int r = vsnprintf(out, cap, fmt, ap);
  va_end(ap);
  return r;
}
extern "C" int vsprintf(char* out, const char* fmt, va_list ap) {
  return vsnprintf(out, (size_t)-1 / 2, fmt, ap);
}
extern "C" int sprintf(char* out, const char* fmt, ...) {
  va_list ap;
  va_start(ap, fmt);
  int r = vsprintf(out, fmt, ap);
  va_end(ap);
  return r;
}
extern "C" int printf(const char* fmt, ...) {
  char b[512];
  va_list ap;
  va_start(ap, fmt);
  int r = vsnprintf(b, sizeof(b), fmt, ap);
  va_end(ap);
  out_str(b);
  out_flush();
  return r;
}
extern "C" int vprintf(const char* fmt, va_list ap) {
  return tipos_vprintf(fmt, ap);
}
extern "C" int fprintf(void* stream, const char* fmt, ...) {
  (void)stream;
  va_list ap;
  va_start(ap, fmt);
  int r = vprintf(fmt, ap);
  va_end(ap);
  return r;
}
extern "C" int vfprintf(void* stream, const char* fmt, va_list ap) {
  (void)stream;
  return vprintf(fmt, ap);
}
extern "C" int puts(const char* s) { out_str(s); out_char('\n'); out_flush(); return 0; }
extern "C" int putchar(int c) { out_char((char)c); out_flush(); return c; }

extern "C" void abort() {
  out_str("abort\n");
  out_flush();
  tipos_abi::exit(134);
}
extern "C" void exit(int code) {
  out_flush();
  tipos_abi::exit(code);
}
extern "C" void _exit(int code) { tipos_abi::exit(code); }
extern "C" void __assert_fail(const char*, const char*, unsigned, const char*) { abort(); }
extern "C" void __cxa_pure_virtual() { abort(); }

// ---------------------------------------------------------------------------
// Tempo
// ---------------------------------------------------------------------------
extern "C" long time(long* t) {
  long s = (long)(tipos_abi::clock_ns() / 1000000000ULL);
  if (t) *t = s;
  return s;
}
extern "C" int gettimeofday(void* tv, void* tz) {
  (void)tz;
  long* p = static_cast<long*>(tv);
  uint64_t ns = tipos_abi::clock_ns();
  if (p) { p[0] = (long)(ns / 1000000000ULL); p[1] = (long)(ns % 1000000000ULL) / 1000; }
  return 0;
}
extern "C" int nanosleep(const void* req, void* rem) {
  (void)rem;
  const long* p = static_cast<const long*>(req);
  if (!p) return -1;
  tipos_abi::sleep_ns((uint64_t)p[0] * 1000000000ULL + (uint64_t)p[1]);
  return 0;
}
extern "C" int sched_yield() { tipos_abi::yield(); return 0; }

// ---------------------------------------------------------------------------
// pthread mínimo (spin/futex sobre a ABI nativa) - o HotSpot usa pouco
// ---------------------------------------------------------------------------
extern "C" int pthread_mutex_init(void* m, const void*) { *(int*)m = 0; return 0; }
extern "C" int pthread_mutex_lock(void* m) {
  volatile int* p = static_cast<volatile int*>(m);
  for (;;) {
    int c = *p;
    if (c == 0 && __atomic_compare_exchange_n(p, &c, 1, false, __ATOMIC_ACQUIRE, __ATOMIC_RELAXED)) return 0;
    tipos_abi::yield();
  }
}
extern "C" int pthread_mutex_trylock(void* m) {
  volatile int* p = static_cast<volatile int*>(m);
  int c = 0;
  return __atomic_compare_exchange_n(p, &c, 1, false, __ATOMIC_ACQUIRE, __ATOMIC_RELAXED) ? 0 : 16;
}
extern "C" int pthread_mutex_unlock(void* m) {
  __atomic_store_n(static_cast<volatile int*>(m), 0, __ATOMIC_RELEASE);
  return 0;
}
extern "C" int pthread_mutex_destroy(void*) { return 0; }
extern "C" int pthread_cond_init(void* c, const void*) { *(int*)c = 0; return 0; }
// Condvar estilo futex: a palavra da condição conta os sinais. O wait
// SOLTA o mutex enquanto dorme (sem isso, quem sinaliza nunca pega o
// lock) e o signal INCREMENTA a palavra antes de acordar (sem isso o
// wakeup se perde entre a leitura e o futex(WAIT) - deadlock do JIT).
extern "C" int pthread_cond_wait(void* c, void* m) {
  volatile int* p = static_cast<volatile int*>(c);
  int v = *p; // lê com o mutex preso
  pthread_mutex_unlock(m);
  while (*p == v) {
    tipos_abi::futex((uint32_t*)p, 0 /*WAIT*/, (uint32_t)v, nullptr);
  }
  pthread_mutex_lock(m);
  return 0;
}
extern "C" int pthread_cond_signal(void* c) {
  volatile int* p = static_cast<volatile int*>(c);
  __atomic_add_fetch(p, 1, __ATOMIC_RELEASE);
  tipos_abi::futex((uint32_t*)p, 1 /*WAKE*/, 1, nullptr);
  return 0;
}
extern "C" int pthread_cond_broadcast(void* c) {
  volatile int* p = static_cast<volatile int*>(c);
  __atomic_add_fetch(p, 1, __ATOMIC_RELEASE);
  tipos_abi::futex((uint32_t*)p, 1 /*WAKE*/, 0x7fffffff, nullptr);
  return 0;
}
extern "C" int pthread_cond_destroy(void*) { return 0; }

extern "C" void tipos_yield(void) { tipos_abi::yield(); }

// Acorda waiters de futex (usado pelos notify do PlatformMonitor).
extern "C" void tipos_futex_wake(void* addr, int n) {
  tipos_abi::futex(addr, 1 /*FUTEX_WAKE*/, (uint32_t)n, nullptr);
}
extern "C" long tipos_futex_wait(void* addr, unsigned int val, const void* timeout) {
  return tipos_abi::futex(addr, 0 /*FUTEX_WAIT*/, val, timeout);
}
