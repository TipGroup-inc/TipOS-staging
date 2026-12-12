#ifndef OS_TIPOS_THREADCRASHPROTECTION_TIPOS_HPP
#define OS_TIPOS_THREADCRASHPROTECTION_TIPOS_HPP

#include "utilities/globalDefinitions.hpp"

class CrashProtectionCallback;

// TipOS: entrega de sinais já existe no kernel (SIGSEGV/SIGBUS...), mas
// crash protection do HotSpot precisa de ucontext/sigaltstack completos,
// que ainda não temos. No-op no bring-up: o callback roda direto.
class ThreadCrashProtection {
public:
  static bool is_crash_protected(Thread* thr) { return false; }
  bool call(CrashProtectionCallback& cb);
  static void check_crash_protection(int signal, Thread* thread) {}
};

#endif // OS_TIPOS_THREADCRASHPROTECTION_TIPOS_HPP
