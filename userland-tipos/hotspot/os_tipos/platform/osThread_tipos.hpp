#ifndef OS_TIPOS_OSTHREAD_TIPOS_HPP
#define OS_TIPOS_OSTHREAD_TIPOS_HPP

#include "runtime/osThreadBase.hpp"
#include "utilities/globalDefinitions.hpp"

// TipOS: OSThread sem pthread/sinais/ucontext. O contexto de thread vive
// no PCB do kernel (regs salvos pelo context_switch).

class OSThread : public OSThreadBase {
  friend class VMStructs;

  intx _thread_id;
  Monitor* _startThread_lock;

public:
  OSThread();
  ~OSThread();

  intx thread_id() const { return _thread_id; }
  void set_thread_id(intx id) { _thread_id = id; }

  Monitor* startThread_lock() const { return _startThread_lock; }

  uintx thread_id_for_printing() const override { return (uintx)_thread_id; }
};

#endif // OS_TIPOS_OSTHREAD_TIPOS_HPP
