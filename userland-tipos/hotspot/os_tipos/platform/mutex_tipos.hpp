#ifndef OS_TIPOS_MUTEX_TIPOS_HPP
#define OS_TIPOS_MUTEX_TIPOS_HPP

#include "memory/allocation.hpp"
#include "runtime/atomicAccess.hpp"
#include "utilities/globalDefinitions.hpp"

// TipOS single-core: mutex por spin (cmpxchg) cedendo a CPU com
// tipos_yield() (int 0x80 SYS_YIELD -> escalonador do TipOS).
// Sem pthread/futex aqui no bring-up (KISS).

extern "C" void tipos_yield(void);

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
  volatile int _notify; // token de notify (0/1)
public:
  PlatformMonitor() : _notify(0) {}
  ~PlatformMonitor() {}
  int wait(uint64_t millis);
  void notify() { AtomicAccess::release_store(&_notify, 1); }
  void notify_all() { AtomicAccess::release_store(&_notify, 1); }
  static void init() {}
};

#endif // OS_TIPOS_MUTEX_TIPOS_HPP
