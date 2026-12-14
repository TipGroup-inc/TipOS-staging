// TipOS :: tipos_libc_ext - o resto da libc que o link do HotSpot pediu:
// stdio, arquivos, conversões, ctype, qsort e os wrappers __*_chk.
// Tudo sobre a ABI nativa do TipOS (int 0x80), sem libc do host em runtime.
//
// **Caminho do Codigo:** `userland-tipos/hotspot/os_tipos/tipos_libc_ext.cpp`

#include <stdio.h>
#include <stdarg.h>
#include <stddef.h>
#include <stdint.h>
#include <string.h>
#include <stdlib.h>
#include <poll.h>
#include <sys/stat.h>
#include <fcntl.h>
#include <unistd.h>
#include <time.h>
#include <dirent.h>
#include <new>

#include "tipos_abi.hpp"

extern "C" int tipos_vprintf(const char* fmt, va_list ap);
extern "C" int tipos_vsnprintf(char* out, size_t cap, const char* fmt, va_list ap);

// ---------------------------------------------------------------------------
// stdio mínimo: FILE do host só como "casco"; o fd vive no nosso campo
// ---------------------------------------------------------------------------
struct TiposFile {
  FILE f;
  int fd;
  int used;
};

static TiposFile g_files[32];
static int g_files_init = 0;

static TiposFile* tf(FILE* f) { return reinterpret_cast<TiposFile*>(f); }

static void init_files() {
  if (g_files_init) return;
  g_files_init = 1;
  for (int i = 0; i < 32; i++) {
    g_files[i].fd = -1;
    g_files[i].used = 0;
  }
  g_files[0].used = 1; g_files[0].fd = 0;
  g_files[1].used = 1; g_files[1].fd = 1;
  g_files[2].used = 1; g_files[2].fd = 2;
}

// Inicialização ESTÁTICA (endereços constantes): o loader do TipOS não roda
// .init_array, então construtor global não serve. Os fd de 0/1/2 são
// ajustados por init_files(), chamada no começo de cada função de stdio.
extern "C" {
FILE* stdin = reinterpret_cast<FILE*>(&g_files[0]);
FILE* stdout = reinterpret_cast<FILE*>(&g_files[1]);
FILE* stderr = reinterpret_cast<FILE*>(&g_files[2]);
}

static FILE* alloc_file(int fd) {
  init_files();
  for (int i = 3; i < 32; i++) {
    if (!g_files[i].used) {
      g_files[i].used = 1;
      g_files[i].fd = fd;
      return &g_files[i].f;
    }
  }
  return nullptr;
}

extern "C" FILE* fopen(const char* path, const char* mode) {
  init_files();
  (void)mode;
  long fd = tipos_abi::open(path);
  if (fd < 0) return nullptr;
  return alloc_file((int)fd);
}
extern "C" FILE* fdopen(int fd, const char* mode) {
  init_files(); (void)mode; return alloc_file(fd); }
extern "C" int fclose(FILE* f) {
  init_files();
  int fd = tf(f)->fd;
  tf(f)->used = 0;
  tf(f)->fd = -1;
  return fd >= 3 ? (int)tipos_abi::close(fd) : 0;
}
extern "C" int fflush(FILE* f) {
  init_files(); (void)f; return 0; }
extern "C" int fileno(FILE* f) {
  init_files(); return tf(f)->fd; }
extern "C" void flockfile(FILE* f) {
  init_files(); (void)f; }
extern "C" void funlockfile(FILE* f) {
  init_files(); (void)f; }

extern "C" size_t fread(void* buf, size_t size, size_t n, FILE* f) {
  init_files();
  size_t total = size * n;
  long r = tipos_abi::read(tf(f)->fd, buf, total);
  if (r <= 0) return 0;
  return (size_t)r / size;
}
extern "C" size_t fwrite(const void* buf, size_t size, size_t n, FILE* f) {
  init_files();
  size_t total = size * n;
  long r = tipos_abi::write(tf(f)->fd, buf, total);
  if (r <= 0) return 0;
  return (size_t)r / size;
}
extern "C" int fputc(int c, FILE* f) {
  init_files();
  char ch = (char)c;
  return tipos_abi::write(tf(f)->fd, &ch, 1) == 1 ? c : -1;
}
extern "C" int getc(FILE* f) {
  init_files();
  unsigned char ch;
  return tipos_abi::read(tf(f)->fd, &ch, 1) == 1 ? ch : -1;
}
extern "C" char* fgets(char* s, int n, FILE* f) {
  init_files();
  int i = 0;
  while (i < n - 1) {
    char ch;
    long r = tipos_abi::read(tf(f)->fd, &ch, 1);
    if (r != 1) break;
    s[i++] = ch;
    if (ch == '\n') break;
  }
  if (i == 0) return nullptr;
  s[i] = 0;
  return s;
}
extern "C" int fseek(FILE* f, long off, int whence) {
  init_files();
  return tipos_abi::lseek(tf(f)->fd, off, whence) < 0 ? -1 : 0;
}
extern "C" long ftell(FILE* f) {
  init_files(); return (long)tipos_abi::lseek(tf(f)->fd, 0, 1); }
extern "C" int ftruncate(int fd, off_t len) {
  return (int)tipos_abi::syscall3(26 /* ftruncate */, fd, (long)len, 0);
}

// ---------------------------------------------------------------------------
// Arquivos no nível POSIX (a ABI nativa não tem flags no open)
// ---------------------------------------------------------------------------
extern "C" int open(const char* path, int flags, ...) {
  (void)flags;
  return (int)tipos_abi::open(path);
}
extern "C" int close(int fd) { return (int)tipos_abi::close(fd); }
extern "C" ssize_t read(int fd, void* buf, size_t n) { return tipos_abi::read(fd, buf, n); }
extern "C" ssize_t write(int fd, const void* buf, size_t n) { return tipos_abi::write(fd, buf, n); }
extern "C" int poll(struct pollfd* fds, nfds_t nfds, int timeout) {
  return (int)tipos_abi::syscall3(13 /* poll */, (long)fds, (long)nfds, timeout);
}
extern "C" int stat(const char* path, struct stat* sbuf) {
  // stat mínimo do kernel (SYS_STAT): modo regular + tamanho real do
  // arquivo do initramfs. A jimage usa o tamanho do /lib/modules.
  if (sbuf == nullptr) return -1;
  return tipos_abi::stat(path, sbuf) == 0 ? 0 : -1;
}
extern "C" void* mmap(void* addr, size_t len, int prot, int flags, int fd, off_t off) {
  return reinterpret_cast<void*>(tipos_abi::mmap(addr, len, prot, flags, fd, (long)off));
}
extern "C" int munmap(void* addr, size_t len) {
  return (int)tipos_abi::munmap(addr, len);
}
extern "C" ssize_t pread(int fd, void* buf, size_t n, off_t off) {
  long old = tipos_abi::lseek(fd, 0, 1);
  tipos_abi::lseek(fd, (long)off, 0);
  long r = tipos_abi::read(fd, buf, n);
  tipos_abi::lseek(fd, old, 0);
  return r;
}
extern "C" off_t lseek(int fd, off_t off, int whence) {
  return (off_t)tipos_abi::lseek(fd, (long)off, whence);
}
extern "C" int __xpg_strerror_r(int err, char* buf, size_t n) {
  const char* s = "TipOS error";
  size_t i = 0;
  while (s[i] && i + 1 < n) { buf[i] = s[i]; i++; }
  if (n) buf[i] = 0;
  (void)err;
  return 0;
}
extern "C" int fcntl(int fd, int cmd, ...) { (void)fd; (void)cmd; return 0; }
extern "C" int unlink(const char* path) { return (int)tipos_abi::syscall3(15, (long)path, 0, 0); }
extern "C" int remove(const char* path) { return unlink(path); }
extern "C" int rename(const char* a, const char* b) { (void)a; (void)b; return -1; }
extern "C" char* realpath(const char* path, char* out) {
  // Sem symlinks/FS real: copia o caminho (nao resolve nada).
  if (path == nullptr) return nullptr;
  if (out == nullptr) {
    size_t n = strlen(path) + 1;
    out = static_cast<char*>(malloc(n));
    if (out == nullptr) return nullptr;
  }
  strcpy(out, path);
  return out;
}
extern "C" DIR* opendir(const char* name) { (void)name; return nullptr; }
extern "C" int closedir(DIR* d) { (void)d; return 0; }

// ---------------------------------------------------------------------------
// Conversões
// ---------------------------------------------------------------------------
extern "C" long strtol(const char* s, char** end, int base) {
  long v = 0;
  int neg = 0;
  while (*s == ' ' || *s == '\t') s++;
  if (*s == '-' || *s == '+') { neg = (*s == '-'); s++; }
  if (base == 0) {
    if (s[0] == '0' && (s[1] == 'x' || s[1] == 'X')) { base = 16; s += 2; }
    else if (s[0] == '0') { base = 8; }
    else base = 10;
  }
  for (;; s++) {
    int d;
    char c = *s;
    if (c >= '0' && c <= '9') d = c - '0';
    else if (c >= 'a' && c <= 'z') d = c - 'a' + 10;
    else if (c >= 'A' && c <= 'Z') d = c - 'A' + 10;
    else break;
    if (d >= base) break;
    v = v * base + d;
  }
  if (end) *end = const_cast<char*>(s);
  return neg ? -v : v;
}
extern "C" long long strtoll(const char* s, char** end, int base) { return (long long)strtol(s, end, base); }
extern "C" unsigned long strtoul(const char* s, char** end, int base) { return (unsigned long)strtol(s, end, base); }
extern "C" unsigned long long strtoull(const char* s, char** end, int base) { return (unsigned long long)strtol(s, end, base); }

extern "C" double strtod(const char* s, char** end) {
  double v = 0;
  int neg = 0;
  while (*s == ' ' || *s == '\t') s++;
  if (*s == '-' || *s == '+') { neg = (*s == '-'); s++; }
  while (*s >= '0' && *s <= '9') { v = v * 10 + (*s - '0'); s++; }
  if (*s == '.') {
    s++;
    double scale = 0.1;
    while (*s >= '0' && *s <= '9') { v += (*s - '0') * scale; scale *= 0.1; s++; }
  }
  if (end) *end = const_cast<char*>(s);
  return neg ? -v : v;
}
// sscanf mínimo: %d/%i/%u/%x/%o (com h/l/ll/z/j/t), %s, %c, %n, %%.
// O DCmdArgument<jlong>::parse_value do HotSpot depende dele (sem isso
// qualquer argumento de comando de diagnóstico "não parseia").
extern "C" int sscanf(const char* s, const char* fmt, ...) {
  va_list ap;
  va_start(ap, fmt);
  const char* start = s;
  int assigned = 0;
  while (*fmt) {
    if (*fmt == ' ' || *fmt == '\t') {
      while (*s == ' ' || *s == '\t' || *s == '\n' || *s == '\r') s++;
      fmt++;
      continue;
    }
    if (*fmt != '%') {
      if (*s != *fmt) break;
      s++;
      fmt++;
      continue;
    }
    fmt++;
    bool suppress = false;
    if (*fmt == '*') { suppress = true; fmt++; }
    int width = 0;
    while (*fmt >= '0' && *fmt <= '9') { width = width * 10 + (*fmt++ - '0'); }
    int len = 0;
    while (*fmt == 'h' || *fmt == 'l' || *fmt == 'z' || *fmt == 'j' || *fmt == 't') {
      if (*fmt == 'l') len++;
      else if (*fmt == 'z' || *fmt == 'j' || *fmt == 't') len = 1;
      fmt++;
    }
    char conv = *fmt ? *fmt++ : 0;
    if (conv == 'n') {
      if (!suppress) *(va_arg(ap, int*)) = (int)(s - start);
      continue;
    }
    if (conv != 'c' && conv != '[') {
      while (*s == ' ' || *s == '\t' || *s == '\n' || *s == '\r') s++;
    }
    if (conv == 'd' || conv == 'i' || conv == 'u' || conv == 'x' || conv == 'X' || conv == 'o') {
      char* end;
      int base = (conv == 'x' || conv == 'X') ? 16 : (conv == 'o') ? 8 : (conv == 'i') ? 0 : 10;
      long long v = strtoll(s, &end, base);
      if (end == s) break;
      s = end;
      if (!suppress) {
        if (len) *(va_arg(ap, long long*)) = v;
        else *(va_arg(ap, int*)) = (int)v;
        assigned++;
      }
    } else if (conv == 's') {
      char* d = suppress ? nullptr : va_arg(ap, char*);
      int n = 0;
      while (*s && *s != ' ' && *s != '\t' && *s != '\n' && (!width || n < width)) {
        if (d) d[n] = *s;
        n++;
        s++;
      }
      if (d) { d[n] = 0; assigned++; }
      else if (n == 0) break;
    } else if (conv == 'c') {
      if (!*s) break;
      if (!suppress) { *(va_arg(ap, char*)) = *s; assigned++; }
      s++;
    } else if (conv == '[') {
      // scanset: %[...] ou %[^...] (o methodMatcher usa "%*[ \t]%n")
      bool negate = false;
      if (*fmt == '^') { negate = true; fmt++; }
      bool set[256] = {false};
      if (*fmt == ']') { set[(unsigned char)']'] = true; fmt++; }
      while (*fmt && *fmt != ']') {
        if (fmt[1] == '-' && fmt[2] != ']' && fmt[2] != 0) {
          for (int ch = (unsigned char)fmt[0]; ch <= (unsigned char)fmt[2]; ch++) set[ch] = true;
          fmt += 3;
        } else {
          set[(unsigned char)*fmt] = true;
          fmt++;
        }
      }
      if (*fmt == ']') fmt++;
      char* d = suppress ? nullptr : va_arg(ap, char*);
      int n = 0;
      while (*s && (!width || n < width)) {
        bool in = set[(unsigned char)*s];
        if (in == negate) break;
        if (d) d[n] = *s;
        n++;
        s++;
      }
      if (d) {
        if (n == 0) break;
        d[n] = 0;
        assigned++;
      }
    } else if (conv == '%') {
      if (*s != '%') break;
      s++;
    } else {
      break;
    }
  }
  va_end(ap);
  return assigned;
}

extern "C" char* strtok_r(char* s, const char* delim, char** save) {
  char* p = s != nullptr ? s : *save;
  while (*p && strchr(delim, *p)) p++;
  if (!*p) { *save = p; return nullptr; }
  char* start = p;
  while (*p && !strchr(delim, *p)) p++;
  if (*p) { *p = 0; p++; }
  *save = p;
  return start;
}

extern "C" size_t strftime(char* s, size_t max, const char* fmt, const struct tm* tm) {
  size_t n = 0;
  if (max == 0) return 0;
  auto put = [&](char c) { if (n + 1 < max) s[n++] = c; };
  auto num = [&](int v, int w) {
    char b[8];
    int i = 8;
    if (v == 0) b[--i] = '0';
    while (v) { b[--i] = (char)('0' + v % 10); v /= 10; }
    while (8 - i < w) b[--i] = '0';
    while (i < 8) put(b[i++]);
  };
  for (; *fmt; fmt++) {
    if (*fmt != '%') { put(*fmt); continue; }
    fmt++;
    switch (*fmt) {
      case 'Y': num(tm->tm_year + 1900, 4); break;
      case 'm': num(tm->tm_mon + 1, 2); break;
      case 'd': num(tm->tm_mday, 2); break;
      case 'H': num(tm->tm_hour, 2); break;
      case 'M': num(tm->tm_min, 2); break;
      case 'S': num(tm->tm_sec, 2); break;
      case 'j': num(tm->tm_yday + 1, 3); break;
      case 'p': put(tm->tm_hour < 12 ? 'A' : 'P'); put('M'); break;
      case '%': put('%'); break;
      case 0: fmt--; break;
      default: put('%'); put(*fmt); break;
    }
  }
  s[n] = 0;
  return n;
}
extern "C" size_t wcsftime(void* s, size_t max, const void* fmt, const void* tm) {
  (void)fmt; (void)tm;
  if (max) reinterpret_cast<wchar_t*>(s)[0] = 0;
  return 0;
}
extern "C" size_t wcstombs(char* dst, const wchar_t* src, size_t n) {
  size_t i = 0;
  if (dst == nullptr) return 0;
  while (i + 1 < n && src[i]) { dst[i] = (char)src[i]; i++; }
  if (n) dst[i] = 0;
  return i;
}
extern "C" char* ctime(const long* t) {
  (void)t;
  static char buf[26] = "Thu Jan  1 00:00:00 1970\n";
  return buf;
}

// ---------------------------------------------------------------------------
// ctype
// ---------------------------------------------------------------------------
extern "C" int isalnum(int c) { return (c >= '0' && c <= '9') || (c >= 'a' && c <= 'z') || (c >= 'A' && c <= 'Z'); }
extern "C" int isascii(int c) { return c >= 0 && c < 128; }
extern "C" int isprint(int c) { return c >= 32 && c < 127; }
extern "C" int isspace(int c) { return c == ' ' || (c >= '\t' && c <= '\r'); }
extern "C" int tolower(int c) { return (c >= 'A' && c <= 'Z') ? c + 32 : c; }

// ---------------------------------------------------------------------------
// qsort / getenv
// ---------------------------------------------------------------------------
extern "C" void qsort(void* base, size_t n, size_t size, int (*cmp)(const void*, const void*)) {
  char* b = static_cast<char*>(base);
  // insertion sort: n pequeno no HotSpot; simples e sem recursão
  for (size_t i = 1; i < n; i++) {
    for (size_t j = i; j > 0 && cmp(b + (j - 1) * size, b + j * size) > 0; j--) {
      for (size_t k = 0; k < size; k++) {
        char t = b[(j - 1) * size + k];
        b[(j - 1) * size + k] = b[j * size + k];
        b[j * size + k] = t;
      }
    }
  }
}
extern "C" char* getenv(const char* name) { (void)name; return nullptr; }

// ---------------------------------------------------------------------------
// math que faltou
// ---------------------------------------------------------------------------
// CUIDADO: __builtin_round/scalbn/frexp NÃO são instruções no x86-64 basico;
// o GCC os baixa para uma chamada à própria função de biblioteca de mesmo
// nome. Dentro da definição delas isso vira `jmp self` (recursão infinita
// por tail call - o C2 do JVM travava chamando frexp no parser!). Implementa
// de verdade.
extern "C" double round(double x) {
  if (__builtin_isnan(x) || __builtin_isinf(x)) return x;
  double ax = x < 0 ? -x : x;
  if (ax >= 4503599627370496.0) return x; // >= 2^52: já inteiro
  double t = (double)(long long)ax;
  if (ax - t >= 0.5) t += 1.0;
  return x < 0 ? -t : t;
}
static double pow2i(int n) { // 2^n para |n| <= 1022
  union { uint64_t u; double d; } v;
  v.u = ((uint64_t)(1023 + n)) << 52;
  return v.d;
}
extern "C" double scalbn(double x, int n) {
  if (x == 0.0 || __builtin_isnan(x) || __builtin_isinf(x)) return x;
  while (n > 1000) { x *= pow2i(1000); n -= 1000; }
  while (n < -1000) { x *= pow2i(-1000); n += 1000; }
  return x * pow2i(n);
}
extern "C" double frexp(double x, int* e) {
  if (__builtin_isnan(x) || __builtin_isinf(x) || x == 0.0) {
    if (e) *e = 0;
    return x;
  }
  int exp = 0;
  double ax = x < 0 ? -x : x;
  while (ax >= 1.0) { ax *= 0.5; exp++; }
  while (ax < 0.5) { ax *= 2.0; exp--; }
  if (e) *e = exp;
  return x < 0 ? -ax : ax;
}
extern "C" float fmaf(float a, float b, float c) { return a * b + c; }
extern "C" float fmodf(float a, float b) { return __builtin_fmodf(a, b); }
extern "C" float log2f(float x) { return (float)__builtin_log2((double)x); }

// ---------------------------------------------------------------------------
// Wrappers _chk (fortify): o tamanho é ignorado no freestanding
// ---------------------------------------------------------------------------
extern "C" void* __memcpy_chk(void* d, const void* s, size_t n, size_t dl) { (void)dl; return memcpy(d, s, n); }
extern "C" void* __memset_chk(void* d, int c, size_t n, size_t dl) { (void)dl; return memset(d, c, n); }
extern "C" char* __strcat_chk(char* d, const char* s, size_t dl) { (void)dl; return strcat(d, s); }
extern "C" char* __strncat_chk(char* d, const char* s, size_t n, size_t dl) { (void)dl; return strncat(d, s, n); }
extern "C" char* __strncpy_chk(char* d, const char* s, size_t n, size_t dl) { (void)dl; return strncpy(d, s, n); }
extern "C" char* __strcpy_chk(char* d, const char* s, size_t dl) { (void)dl; return strcpy(d, s); }
extern "C" int __printf_chk(int flag, const char* fmt, ...) {
  (void)flag;
  va_list ap;
  va_start(ap, fmt);
  int r = tipos_vprintf(fmt, ap);
  va_end(ap);
  return r;
}
extern "C" int __fprintf_chk(FILE* f, int flag, const char* fmt, ...) {
  (void)f; (void)flag;
  va_list ap;
  va_start(ap, fmt);
  int r = tipos_vprintf(fmt, ap);
  va_end(ap);
  return r;
}
extern "C" int __vfprintf_chk(FILE* f, int flag, const char* fmt, va_list ap) {
  (void)f; (void)flag;
  return tipos_vprintf(fmt, ap);
}
extern "C" int __vsnprintf_chk(char* s, size_t n, int flag, size_t sl, const char* fmt, va_list ap) {
  (void)flag; (void)sl;
  return tipos_vsnprintf(s, n, fmt, ap);
}

// ---------------------------------------------------------------------------
// Runtime C++ mínimo
// ---------------------------------------------------------------------------
extern "C" void* __dso_handle = nullptr;
extern "C" int __cxa_atexit(void (*fn)(void*), void* arg, void* dso) {
  (void)fn; (void)arg; (void)dso;
  return 0; // sem atexit no bring-up
}
extern "C" int __cxa_thread_atexit(void (*fn)(void*), void* arg, void* dso) {
  (void)fn; (void)arg; (void)dso;
  return 0;
}

// forte.cpp referencia este símbolo C
extern "C" void collector_func_load(char* name, void* a1, void* a2, void* vaddr,
                                   int size, int zero, void* a3) {
  (void)name; (void)a1; (void)a2; (void)vaddr; (void)size; (void)zero; (void)a3;
}

// "breakpoint" C referenciado por assembly/forte
extern "C" void breakpoint() {}

// libstdc++ mínimo: std::nothrow (usado por new (std::nothrow))
namespace std {
const nothrow_t nothrow;
}

// ---------------------------------------------------------------------------
// Stubs POSIX para o link estatico dos nativos do java.base.
// A tabela de nativos (scripts/gen-jni-native-table.py) puxa todos os
// objetos do libjava, e varios deles (ProcessImpl, NetworkInterface,
// TimeZone_md, ...) referenciam funcoes POSIX que o TipOS freestanding
// nao tem. O identificador C++ e unico e o label asm emite o nome POSIX,
// evitando conflito com os headers.
// ---------------------------------------------------------------------------
extern "C" {
// environ vazio (ProcessEnvironment_md itera sobre ele)
static char* g_empty_environ[1] = { nullptr };
char** tipos_environ __asm__("environ") = g_empty_environ;

#define TIPOS_STUB_INT(name) \
  int tipos_stub_##name() __asm__(#name); \
  int tipos_stub_##name() { return -1; }
#define TIPOS_STUB_PTR(name) \
  void* tipos_stub_##name() __asm__(#name); \
  void* tipos_stub_##name() { return nullptr; }

TIPOS_STUB_INT(access)
TIPOS_STUB_INT(bind)
TIPOS_STUB_INT(chdir)
TIPOS_STUB_INT(chmod)
TIPOS_STUB_INT(connect)
TIPOS_STUB_INT(dlclose)
TIPOS_STUB_INT(dup2)
TIPOS_STUB_INT(execve)
TIPOS_STUB_INT(execvp)
TIPOS_STUB_INT(fork)
TIPOS_STUB_INT(fstat)
TIPOS_STUB_INT(fsync)
TIPOS_STUB_INT(getegid)
TIPOS_STUB_INT(geteuid)
TIPOS_STUB_INT(getgid)
TIPOS_STUB_INT(gethostname)
TIPOS_STUB_INT(getnameinfo)
TIPOS_STUB_INT(getppid)
int tipos_stub_getpid() __asm__("getpid");
int tipos_stub_getpid() { return 1; }
TIPOS_STUB_INT(getsockopt)
TIPOS_STUB_INT(getuid)
TIPOS_STUB_INT(inet_pton)
TIPOS_STUB_INT(ioctl)
int tipos_stub_isatty() __asm__("isatty");
int tipos_stub_isatty() { return 0; }
TIPOS_STUB_INT(kill)
TIPOS_STUB_INT(lstat)
TIPOS_STUB_INT(madvise)
TIPOS_STUB_INT(mincore)
TIPOS_STUB_INT(mkdir)
TIPOS_STUB_INT(msync)
TIPOS_STUB_INT(pathconf)
TIPOS_STUB_INT(pipe)
TIPOS_STUB_INT(posix_spawn)
TIPOS_STUB_INT(recvfrom)
TIPOS_STUB_INT(sendto)
TIPOS_STUB_INT(setsockopt)
TIPOS_STUB_INT(sigaction)
TIPOS_STUB_INT(sigemptyset)
TIPOS_STUB_INT(sigprocmask)
TIPOS_STUB_INT(statvfs)
TIPOS_STUB_INT(sysconf)
TIPOS_STUB_INT(tcgetattr)
TIPOS_STUB_INT(tcsetattr)
TIPOS_STUB_INT(uname)
TIPOS_STUB_INT(utimes)
TIPOS_STUB_INT(vfork)
TIPOS_STUB_INT(waitid)
TIPOS_STUB_INT(waitpid)
TIPOS_STUB_INT(JVM_RaiseSignal)
TIPOS_STUB_INT(JVM_RegisterSignal)
TIPOS_STUB_INT(os_getChildren)
TIPOS_STUB_INT(os_getCmdlineAndUserInfo)
TIPOS_STUB_INT(os_getParentPidAndTimings)
TIPOS_STUB_INT(os_initNative)

TIPOS_STUB_PTR(getpwuid)
TIPOS_STUB_PTR(getpwuid_r)
TIPOS_STUB_PTR(readdir)
TIPOS_STUB_PTR(signal)
static char g_cwd[512] = "/";
char* tipos_stub_getcwd(char* buf, size_t n) __asm__("getcwd");
char* tipos_stub_getcwd(char* buf, size_t n) {
  if (!buf) return nullptr;
  size_t l = strlen(g_cwd);
  if (n <= l) return nullptr;
  memcpy(buf, g_cwd, l + 1);
  return buf;
}
char* tipos_stub_setlocale() __asm__("setlocale");
char* tipos_stub_setlocale() { return const_cast<char*>("C"); }
char* tipos_stub_nl_langinfo() __asm__("nl_langinfo");
char* tipos_stub_nl_langinfo() { return const_cast<char*>(""); }
TIPOS_STUB_PTR(localtime_r)
TIPOS_STUB_PTR(gmtime_r)

char* tipos_stub_strerror() __asm__("strerror");
char* tipos_stub_strerror() { return const_cast<char*>("erro"); }

long tipos_stub_readlink() __asm__("readlink");
long tipos_stub_readlink() { return -1; }

void tipos_stub_tzset() __asm__("tzset");
void tipos_stub_tzset() {}

int tipos_snprintf_chk(char* s, size_t maxlen, int flag, size_t slen,
                      const char* fmt, ...) __asm__("__snprintf_chk");
int tipos_snprintf_chk(char* s, size_t maxlen, int flag, size_t slen,
                      const char* fmt, ...) {
  (void)flag; (void)slen;
  va_list ap; va_start(ap, fmt);
  int r = tipos_vsnprintf(s, maxlen, fmt, ap);
  va_end(ap);
  return r;
}

int tipos_isoc23_fscanf(void* f, const char* fmt, ...) __asm__("__isoc23_fscanf");
int tipos_isoc23_fscanf(void* f, const char* fmt, ...) { (void)f; (void)fmt; return -1; }

void tipos_longjmp_chk(void* buf, int v) __asm__("__longjmp_chk");
void tipos_longjmp_chk(void* buf, int v) { (void)buf; (void)v; for (;;) {} }
} // extern "C"
