// TipOS :: tipos_libc_str.c - funções de string que o glibc declara com
// overloads em C++ (strchr/strrchr/strstr...). Compilado como C puro
// (gnu17), como o BataraOS fez: em C++ o header do host redireciona as
// definições e gera declaração ambígua.
//
// **Caminho do Codigo:** `userland-tipos/hotspot/os_tipos/tipos_libc_str.c`

#include <stddef.h>

char* strchr(const char* s, int c) {
  for (;; s++) {
    if (*s == (char)c) return (char*)s;
    if (!*s) return 0;
  }
}

char* strrchr(const char* s, int c) {
  const char* r = 0;
  for (;; s++) {
    if (*s == (char)c) r = s;
    if (!*s) return (char*)r;
  }
}

char* strstr(const char* h, const char* n) {
  size_t i;
  if (!*n) return (char*)h;
  for (; *h; h++) {
    for (i = 0; n[i] && h[i] == n[i]; i++) {
    }
    if (!n[i]) return (char*)h;
  }
  return 0;
}

void* memchr(const void* s, int c, size_t n) {
  const unsigned char* p = (const unsigned char*)s;
  for (size_t i = 0; i < n; i++) {
    if (p[i] == (unsigned char)c) return (void*)(p + i);
  }
  return 0;
}

char* strpbrk(const char* s, const char* accept) {
  for (; *s; s++) {
    for (const char* a = accept; *a; a++) {
      if (*s == *a) return (char*)s;
    }
  }
  return 0;
}

char* stpcpy(char* d, const char* s) {
  while ((*d = *s)) { d++; s++; }
  return d;
}
