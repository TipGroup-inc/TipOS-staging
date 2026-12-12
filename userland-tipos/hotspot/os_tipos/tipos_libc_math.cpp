// TipOS :: tipos_libc_math.cpp - funções de math do HotSpot sem libm do
// host. As transcendentes usam as instruções x87 (fyl2x/f2xm1/fsin/fpatan),
// que dão precisão de double e não dependem de tabelas.
//
// **Caminho do Codigo:** `userland-tipos/hotspot/os_tipos/tipos_libc_math.cpp`

#include <math.h>
#include <stdint.h>

extern "C" double fabs(double x) { return __builtin_fabs(x); }
extern "C" float fabsf(float x) { return __builtin_fabsf(x); }
extern "C" double sqrt(double x) { return __builtin_sqrt(x); }
extern "C" float sqrtf(float x) { return __builtin_sqrtf(x); }
extern "C" double floor(double x) { return __builtin_floor(x); }
extern "C" double ceil(double x) { return __builtin_ceil(x); }
extern "C" double trunc(double x) { return __builtin_trunc(x); }
extern "C" double rint(double x) { return __builtin_rint(x); }
extern "C" double nearbyint(double x) { return __builtin_nearbyint(x); }
extern "C" double copysign(double x, double y) { return __builtin_copysign(x, y); }
extern "C" double fma(double x, double y, double z) { return x * y + z; }
extern "C" double fmod(double x, double y) { return __builtin_fmod(x, y); }

// --- x87: log2, exp2, sin, cos, tan, atan2 ---
extern "C" double log2(double x) {
  double r;
  __asm__ __volatile__("fld1\n\tfldl %1\n\tfyl2x\n\tfstpl %0"
                       : "=m"(r) : "m"(x) : "st");
  return r;
}
extern "C" double log(double x) { return log2(x) * 0.69314718055994530942; }
extern "C" double log10(double x) { return log2(x) * 0.30102999566398119521; }

extern "C" double exp2(double t) {
  double r;
  __asm__ __volatile__(
      "fldl %1\n\t"
      "fld %%st(0)\n\t"
      "frndint\n\t"          // st0 = n
      "fsubr %%st(1), %%st(0)\n\t" // st0 = t - n (parte fracionária)
      "f2xm1\n\t"
      "fld1\n\t"
      "faddp\n\t"
      "fscale\n\t"
      "fstp %%st(1)\n\t"
      "fstpl %0"
      : "=m"(r) : "m"(t) : "st");
  return r;
}
extern "C" double exp(double x) { return exp2(x * 1.4426950408889634074); }
extern "C" double pow(double x, double y) {
  if (x == 0.0) return 0.0;
  return exp(y * log(x));
}

extern "C" double sin(double x) {
  double r;
  __asm__ __volatile__("fldl %1\n\tfsin\n\tfstpl %0" : "=m"(r) : "m"(x) : "st");
  return r;
}
extern "C" double cos(double x) {
  double r;
  __asm__ __volatile__("fldl %1\n\tfcos\n\tfstpl %0" : "=m"(r) : "m"(x) : "st");
  return r;
}
extern "C" double tan(double x) {
  double r;
  __asm__ __volatile__("fldl %1\n\tfptan\n\tfstp %%st(0)\n\tfstpl %0"
                       : "=m"(r) : "m"(x) : "st");
  return r;
}
extern "C" double atan2(double y, double x) {
  double r;
  __asm__ __volatile__("fldl %1\n\tfldl %2\n\tfpatan\n\tfstpl %0"
                       : "=m"(r) : "m"(y), "m"(x) : "st");
  return r;
}
extern "C" double atan(double x) { return atan2(x, 1.0); }
extern "C" double asin(double x) { return atan2(x, sqrt(1.0 - x * x)); }
extern "C" double acos(double x) { return atan2(sqrt(1.0 - x * x), x); }
