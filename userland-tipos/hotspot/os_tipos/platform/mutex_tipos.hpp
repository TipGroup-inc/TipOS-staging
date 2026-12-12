#ifndef OS_TIPOS_MUTEX_TIPOS_HPP
#define OS_TIPOS_MUTEX_TIPOS_HPP

#include "memory/allocation.hpp"
#include "runtime/atomicAccess.hpp"
#include "utilities/globalDefinitions.hpp"

// TipOS single-core: mutex por spin (cmpxchg) cedendo a CPU com
// tipos_yield() (int 0x80 SYS_YIELD -> escalonador do TipOS).
// Sem pthread/futex aqui no bring-up (KISS).

extern "C" void tipos_yield(void);
// Acorda waiters do futex (implementado em tipos_libc.cpp).
extern "C" void tipos_futex_wake(void* addr, int n);
extern "C" long tipos_futex_wait(void* addr, unsigned int val, const void* timeout);

static inline void tipos_spin_pause() {
#if defined(__x86_64__)
  __asm__ __volatile__("pause");
#endif
}

class PlatformMutex : public CHeapObj<mtSynchronizer> {
  volatile int _lock; // 0 livre, 1 tomado
public:
  PlatformMutex() : _lock(0) {}
  ~PlatformMutex() {}
  void lock() {
    while (AtomicAccess::cmpxchg(&_lock, 0, 1) != 0) {
      tipos_spin_pause();
      tipos_yield();
    }
  }
  void unlock() { AtomicAccess::release_store(&_lock, 0); }
  bool try_lock() { return AtomicAccess::cmpxchg(&_lock, 0, 1) == 0; }
  static void init() {}
};

class PlatformMonitor : public PlatformMutex {
  // Contador de eventos (não token 0/1): o waiter lê a sequência ANTES de
  // dormir e o futex compara atomicamente no kernel - sem wake perdido.
  volatile int _notify;
public:
  PlatformMonitor() : _notify(0) {}
  ~PlatformMonitor() {}
  // Igual ao pthread_cond_wait: SOLTA o mutex enquanto espera e retoma
  // depois - o Monitor::wait do HotSpot conta com isso, baka~ >_<
  int wait(uint64_t millis);
  void notify() {
    AtomicAccess::add(&_notify, 1);
    tipos_futex_wake((void*)&_notify, 1);
  }
  void notify_all() {
    AtomicAccess::add(&_notify, 1);
    tipos_futex_wake((void*)&_notify, 0x7fffffff);
  }
  static void init() {}
};

#endif // OS_TIPOS_MUTEX_TIPOS_HPP
