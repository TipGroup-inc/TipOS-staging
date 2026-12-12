#ifndef OS_TIPOS_PARK_TIPOS_HPP
#define OS_TIPOS_PARK_TIPOS_HPP

#include "memory/allocation.hpp"
#include "runtime/atomicAccess.hpp"
#include "utilities/globalDefinitions.hpp"

// TipOS single-core: park/unpark por permit + yield (o park cede a CPU
// ao escalonador até o permit chegar). O comentário em
// share/runtime/park.hpp permite implementação degenerada; aqui ela é
// funcional com o escalonador do TipOS.

class PlatformParker {
  NONCOPYABLE(PlatformParker);
protected:
  volatile int _counter; // permit: 0 ou 1
public:
  PlatformParker() : _counter(0) {}
  ~PlatformParker() {}
};

class PlatformEvent : public CHeapObj<mtSynchronizer> {
protected:
  volatile int _event; // permit: 0/1
  volatile int _nParked;
  ~PlatformEvent() { guarantee(false, "invariant"); } // imortal
public:
  PlatformEvent() : _event(0), _nParked(0) {}
  void park();
  int park(jlong millis);
  int park_nanos(jlong nanos);
  void unpark();
  void reset() { _event = 0; }
};

#endif // OS_TIPOS_PARK_TIPOS_HPP
