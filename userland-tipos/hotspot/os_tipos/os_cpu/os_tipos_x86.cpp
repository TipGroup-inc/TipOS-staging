// TipOS :: os_tipos_x86.cpp - camada os arch-level (x86_64) do port.
// Espelha os_cpu/linux_x86 sem as partes de ucontext/sinais que o TipOS
// ainda não entrega. O setup-tipos-tree.sh copia este arquivo pra
// os_cpu/tipos_x86/ da árvore.
//
// **Caminho do Codigo:** `userland-tipos/hotspot/os_tipos/os_cpu/os_tipos_x86.cpp`

#include "asm/macroAssembler.hpp"
#include "asm/macroAssembler.inline.hpp"
#include "runtime/frame.inline.hpp"
#include "runtime/javaThread.hpp"
#include "runtime/os.hpp"
#include "runtime/thread.hpp"

// ---------------------------------------------------------------------------
// MacroAssembler
// ---------------------------------------------------------------------------
void MacroAssembler::int3() {
  call(RuntimeAddress(CAST_FROM_FN_PTR(address, os::breakpoint)));
}

// ---------------------------------------------------------------------------
// JavaThread
// ---------------------------------------------------------------------------
frame JavaThread::pd_last_frame() {
  assert(has_last_Java_frame(), "must have last_Java_sp() when suspended");
  vmassert(_anchor.last_Java_pc() != nullptr, "not walkable");
  return frame(_anchor.last_Java_sp(), _anchor.last_Java_fp(),
               _anchor.last_Java_pc());
}

bool JavaThread::pd_get_top_frame_for_signal_handler(frame* fr_addr,
                                                    void* ucontext,
                                                    bool isInJava) {
  assert(Thread::current() == this, "caller must be current thread");
  return pd_get_top_frame(fr_addr, ucontext, isInJava);
}

bool JavaThread::pd_get_top_frame_for_profiling(frame* fr_addr, void* ucontext,
                                                bool isInJava) {
  return pd_get_top_frame(fr_addr, ucontext, isInJava);
}

bool JavaThread::pd_get_top_frame(frame* fr_addr, void* ucontext, bool isInJava) {
  // Com last_Java_frame, ele é mais confiável que o ucontext.
  if (has_last_Java_frame() && frame_anchor()->walkable()) {
    *fr_addr = pd_last_frame();
    return true;
  }
  if (isInJava && ucontext != nullptr) {
    intptr_t* ret_fp;
    intptr_t* ret_sp;
    address addr = os::fetch_frame_from_context(ucontext, &ret_sp, &ret_fp);
    if (addr == nullptr || ret_sp == nullptr) {
      return false;
    }
    frame ret_frame(ret_sp, ret_fp, addr);
    if (!ret_frame.safe_for_sender(this)) {
      return false;
    }
    *fr_addr = ret_frame;
    return true;
  }
  return false;
}

void JavaThread::cache_global_variables() {}

// ---------------------------------------------------------------------------
// os (arch-level)
// ---------------------------------------------------------------------------
address os::current_stack_pointer() {
  return (address)__builtin_frame_address(0);
}

char* os::non_memory_address_word() {
  // Nunca pode parecer um endereço devolvido por reserve_memory.
  return (char*)-1;
}

address os::fetch_frame_from_context(const void* ucVoid, intptr_t** ret_sp,
                                     intptr_t** ret_fp) {
  // Sem ucontext por enquanto: o kernel do TipOS entrega o sinal sem
  // siginfo/ucontext (o handler recebe só o número).
  (void)ucVoid;
  if (ret_sp) *ret_sp = nullptr;
  if (ret_fp) *ret_fp = nullptr;
  return nullptr;
}

frame os::fetch_frame_from_context(const void* ucVoid) {
  intptr_t* sp;
  intptr_t* fp;
  address epc = fetch_frame_from_context(ucVoid, &sp, &fp);
  return frame(sp, fp, epc);
}

frame os::get_sender_for_C_frame(frame* fr) {
  return frame(fr->sender_sp(), fr->link(), fr->sender_pc());
}

static intptr_t* _get_previous_fp() {
  // ebp é o frame de _get_previous_fp; o chamador quer o do caller.
  register intptr_t** ebp __asm__("rbp");
  return *ebp;
}

frame os::current_frame() {
  intptr_t* fp = _get_previous_fp();
  frame myframe((intptr_t*)os::current_stack_pointer(), (intptr_t*)fp,
                CAST_FROM_FN_PTR(address, os::current_frame));
  if (os::is_first_C_frame(&myframe)) {
    return frame(); // stack não caminhável
  }
  return os::get_sender_for_C_frame(&myframe);
}

void os::print_context(outputStream* st, const void* context) {
  (void)st;
  (void)context;
}

void os::print_register_info(outputStream* st, const void* context, int& continuation) {
  (void)st;
  (void)context;
  (void)continuation;
}

void os::setup_fpu() {}

int os::extra_bang_size_in_bytes() {
  // "bang" completo de uma cache line na stack (JDK-8050147).
  return 64;
}

#ifndef PRODUCT
// O os_linux_x86 define isso só em debug (assert de alinhamento da stack).
void os::verify_stack_alignment() {
  assert(((intptr_t)os::current_stack_pointer() & (StackAlignmentInBytes - 1)) == 0,
         "incorrect stack alignment");
}
#endif

size_t os::_compiler_thread_min_stack_allowed = 48 * K;
size_t os::_java_thread_min_stack_allowed = 40 * K;
size_t os::_vm_internal_thread_min_stack_allowed = 64 * K;
