#ifndef OS_TIPOS_SEMAPHORE_TIPOS_HPP
#define OS_TIPOS_SEMAPHORE_TIPOS_HPP

#include "runtime/atomicAccess.hpp"
#include "utilities/globalDefinitions.hpp"

// TipOS single-core: semáforo por spin + cmpxchg, cedendo a CPU com
// tipos_yield().

extern "C" void tipos_yield(void);

class SemaphoreImpl {
  volatile uint _count;
public:
  explicit SemaphoreImpl(uint initial = 0) : _count(initial) {}
  void signal(uint count = 1) { AtomicAccess::add(&_count, count); }
  void wait() {
    for (;;) {
      uint c = _count;
      if (c > 0 && AtomicAccess::cmpxchg(&_count, c, c - 1) == c) return;
      tipos_yield();
    }
  }
  bool trywait() {
    uint c = _count;
    while (c > 0) {
      if (AtomicAccess::cmpxchg(&_count, c, c - 1) == c) return true;
      c = _count;
    }
    return false;
  }
};

#endif // OS_TIPOS_SEMAPHORE_TIPOS_HPP
