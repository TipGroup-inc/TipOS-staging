// TipOS :: tipos_start.cpp - inicialização do libjvm no TipOS: TLS por
// thread a partir do PT_TLS do próprio executável (via auxv) e o launcher
// que chama JNI_CreateJavaVM.
//
// **Caminho do Codigo:** `userland-tipos/hotspot/os_tipos/tipos_start.cpp`

#include <stddef.h>
#include <stdint.h>
#include <string.h>
#include <jni.h>

#include "tipos_abi.hpp"

extern "C" jint JNI_OnLoad_libjava(JavaVM* vm, void* reserved);

namespace {

// auxv do Linux/TipOS
enum : unsigned long {
  AT_NULL = 0,
  AT_PHDR = 3,
  AT_PHENT = 4,
  AT_PHNUM = 5,
};

// ELF
constexpr uint32_t PT_TLS = 7;

uint64_t auxv_get(unsigned long* sp, unsigned long type) {
  unsigned long argc = sp[0];
  unsigned long* p = sp + 1 + argc + 1; // pula argc/argv e o NULL
  while (*p) p++;                       // envp
  p++;                                 // NULL do envp
  while (p[0] != AT_NULL) {
    if (p[0] == type) return p[1];
    p += 2;
  }
  return 0;
}

uint64_t align_up(uint64_t v, uint64_t a) {
  return a <= 1 ? v : (v + a - 1) & ~(a - 1);
}

/// Monta o bloco TLS da thread principal e aponta o FS.base pra ele.
/// x86_64 usa o modelo "variant II": o bloco TLS fica ABAIXO do thread
/// pointer (TCB). O linker computa @tpoff = offset - memsz; então
/// TP = bloco + align_up(memsz, align).
// Guarda a imagem TLS do executável p/ as threads criadas depois.
uint64_t g_tls_vaddr = 0;
uint64_t g_tls_filesz = 0;
uint64_t g_tls_memsz = 0;
uint64_t g_tls_align = 8;

void tls_init(unsigned long* sp) {
  uint64_t phdr = auxv_get(sp, AT_PHDR);
  uint64_t phent = auxv_get(sp, AT_PHENT);
  uint64_t phnum = auxv_get(sp, AT_PHNUM);
  if (phdr == 0 || phent == 0 || phnum == 0) {
    return;
  }
  for (uint64_t i = 0; i < phnum; i++) {
    const uint8_t* ph = reinterpret_cast<const uint8_t*>(phdr + i * phent);
    uint32_t type = *reinterpret_cast<const uint32_t*>(ph);
    if (type != PT_TLS) continue;
    uint64_t vaddr = *reinterpret_cast<const uint64_t*>(ph + 16);
    uint64_t filesz = *reinterpret_cast<const uint64_t*>(ph + 32);
    uint64_t memsz = *reinterpret_cast<const uint64_t*>(ph + 40);
    uint64_t align = *reinterpret_cast<const uint64_t*>(ph + 48);
    g_tls_vaddr = vaddr;
    g_tls_filesz = filesz;
    g_tls_memsz = memsz;
    g_tls_align = align ? align : 8;
    // TCB de 0x100 bytes acima do TP (o kernel grava o tid em fs:0x30).
    uint64_t total = align_up(memsz, align ? align : 8) + 0x100;
    long blk = tipos_abi::mmap(nullptr, total, tipos_abi::PROT_READ | tipos_abi::PROT_WRITE,
                              tipos_abi::MAP_PRIVATE | tipos_abi::MAP_ANONYMOUS, -1, 0);
    if (blk < 0 && blk > -4096) return;
    uint8_t* block = reinterpret_cast<uint8_t*>(blk);
    memcpy(block, reinterpret_cast<const void*>(vaddr), filesz);
    uint64_t tp = reinterpret_cast<uint64_t>(block) + align_up(memsz, align ? align : 8);
    tipos_abi::set_tls(reinterpret_cast<void*>(tp));
    return;
  }
}

} // namespace

/// Bloco TLS de uma thread nova (chamado pelo os::create_thread): copia a
/// imagem TLS do executável e devolve o thread pointer (TP). O TCB de
/// 0x100 bytes fica acima do TP (o kernel grava o tid em fs:0x30).
extern "C" void* tipos_tls_new() {
  if (g_tls_memsz == 0) {
    return nullptr;
  }
  uint64_t total = align_up(g_tls_memsz, g_tls_align) + 0x100;
  long blk = tipos_abi::mmap(nullptr, total, tipos_abi::PROT_READ | tipos_abi::PROT_WRITE,
                            tipos_abi::MAP_PRIVATE | tipos_abi::MAP_ANONYMOUS, -1, 0);
  if (blk < 0 && blk > -4096) {
    return nullptr;
  }
  uint8_t* block = reinterpret_cast<uint8_t*>(blk);
  memcpy(block, reinterpret_cast<const void*>(g_tls_vaddr), g_tls_filesz);
  return reinterpret_cast<void*>(reinterpret_cast<uint64_t>(block) +
                                 align_up(g_tls_memsz, g_tls_align));
}

/// Chamado pelo _start (tipos_start.S). Nunca retorna.
extern "C" void (*__init_array_start[])();
extern "C" void (*__init_array_end[])();

extern "C" void tipos_start_c(unsigned long* sp) {
  ::printf("tipos: _start sp=%p argc=%lu\n", (void*)sp, sp[0]);
  // argv: sp[0]=argc, sp[1..]=argv. `jvm Hello` roda Hello.main.
  unsigned long argc = sp[0];
  // Separa a linha de comando em opcoes da VM, classe e argumentos do
  // main, como o launcher do JDK: `java --verbose:class -Xint Foo a b`.
  // `--flag` vira `-flag` (o HotSpot conhece -verbose:class); `-X...`/
  // `-XX:` passam como estao. O 1o argumento sem '-' e a classe.
  const char* app_class = nullptr;
  unsigned long app_arg0 = argc; // argv[] do 1o argumento do main
  static char opt_store[12][96];
  JavaVMOption user_opts[12];
  int n_user = 0;
  for (unsigned long i = 1; i < argc; i++) {
    const char* a = (const char*)sp[1 + i];
    if (a[0] == '-' && app_class == nullptr) {
      const char* src = (a[1] == '-') ? a + 1 : a;
      // -verbose:class e opcao do launcher do JDK (vira logging), nao
      // do HotSpot. Traduz para o equivalente em -Xlog.
      {
        const char* v = "-verbose:class";
        const char* x = "-Xlog:class+load=info";
        unsigned k = 0;
        while (v[k] && src[k] == v[k]) k++;
        if (v[k] == 0 && src[k] == 0) src = x;
      }
      unsigned len = 0;
      while (src[len]) len++;
      if (n_user < 12 && len < sizeof(opt_store[0])) {
        for (unsigned k = 0; k <= len; k++) opt_store[n_user][k] = src[k];
        user_opts[n_user].optionString = opt_store[n_user];
        user_opts[n_user].extraInfo = nullptr;
        n_user++;
      }
    } else if (app_class == nullptr) {
      app_class = a;
      app_arg0 = i + 1;
    }
  }
  tls_init(sp);
  // Construtores estáticos do C++ (.init_array): o loader do kernel não
  // roda eles; sem isso os statics do HotSpot ficam zerados (crash em
  // defaultStream, GCConfig...). Símbolos vêm do link (--defsym).
  for (void (**p)() = __init_array_start; p != __init_array_end; p++) {
    (*p)();
  }
  ::printf("tipos: tls+ctores ok\n");

  // Launcher mínimo: cria a VM com opções de bring-up e tenta uma classe.
  // opts[] tem espaco para as de bring-up + as do usuario (max 12).
  JavaVMOption opts[32];
  int n = 0;
  opts[n++].optionString = const_cast<char*>("-Xms8m");
  opts[n++].optionString = const_cast<char*>("-Xmx32m");
  opts[n++].optionString = const_cast<char*>("-XX:ReservedCodeCacheSize=16m");
  opts[n++].optionString = const_cast<char*>("-XX:MaxMetaspaceSize=32m");
  opts[n++].optionString = const_cast<char*>("-XX:CompressedClassSpaceSize=8m");
  // Sem oops comprimidos: o heap não precisa de base especial (o HotSpot
  // pedia 0xfe000000, fora do nosso mapa de 1 GB) e não há class space -
  // que é o nó do metaspace que está quebrando (chunk abaixo do base).
  opts[n++].optionString = const_cast<char*>("-XX:-UseCompressedOops");
  opts[n++].optionString = const_cast<char*>("-XX:-UseCompressedClassPointers");
  opts[n++].optionString = const_cast<char*>("-XX:+UseSerialGC");
  opts[n++].optionString = const_cast<char*>("-Xcomp");
  opts[n++].optionString = const_cast<char*>("-XX:+UnlockDiagnosticVMOptions");
  opts[n++].optionString = const_cast<char*>("-XX:-ImplicitNullChecks");
  // imprime a stack trace Java se o initPhase2 falhar
  opts[n++].optionString = const_cast<char*>("-Xlog:init=debug");
  // PerfMemory é stub no TipOS: sem perf data o Management::init não
  // tenta criar as variáveis (management_init é o próximo bloqueio).
  opts[n++].optionString = const_cast<char*>("-XX:-UsePerfData");
  // Depois das de bring-up: as do usuario vencem (ex.: -Xint no lugar
  // do -Xcomp padrao).
  for (int i = 0; i < n_user && n < (int)(sizeof(opts) / sizeof(opts[0])); i++) {
    opts[n++] = user_opts[i];
  }
  JavaVMInitArgs args;
  args.version = JNI_VERSION_24;
  args.nOptions = n;
  args.options = opts;
  args.ignoreUnrecognized = JNI_TRUE;

  JavaVM* vm = nullptr;
  JNIEnv* env = nullptr;
  ::printf("tipos: JNI_CreateJavaVM...\n");
  jint r = JNI_CreateJavaVM(&vm, reinterpret_cast<void**>(&env), &args);
  ::printf("tipos: JNI_CreateJavaVM -> %d\n", (int)r);
  if (r == JNI_OK && env != nullptr) {
    // Registra os nativos do java.base (no build normal é o launcher que
    // faz dlopen de libjava + JNI_OnLoad).
    jint ov = JNI_OnLoad_libjava(vm, nullptr);
    ::printf("tipos: JNI_OnLoad_libjava -> %d\n", (int)ov);
    jclass obj = env->FindClass("java/lang/Object");
    ::printf("tipos: FindClass(java/lang/Object) -> %p\n", (void*)obj);
    // Executa código Java de verdade: Math.abs(-7) via JNI.
    if (app_class != nullptr) {
      // `jvm <Classe>`: roda <Classe>.main(String[])
      jclass c = env->FindClass(app_class);
      if (c == nullptr) {
        ::printf("tipos: FindClass(%s) falhou\n", app_class);
        env->ExceptionDescribe();
      } else {
        jmethodID mid = env->GetStaticMethodID(c, "main", "([Ljava/lang/String;)V");
        if (mid == nullptr) {
          ::printf("tipos: main(String[]) nao encontrado em %s\n", app_class);
          env->ExceptionDescribe();
        } else {
          // String[] com os argumentos depois da classe (se houver).
          int nargs = (argc > app_arg0) ? (int)(argc - app_arg0) : 0;
          jobjectArray jargs = nullptr;
          if (nargs > 0) {
            jclass sc = env->FindClass("java/lang/String");
            jargs = env->NewObjectArray(nargs, sc, nullptr);
            for (int i = 0; i < nargs; i++) {
              jstring js = env->NewStringUTF((const char*)sp[1 + app_arg0 + i]);
              env->SetObjectArrayElement(jargs, i, js);
              env->DeleteLocalRef(js);
            }
          }
          env->CallStaticVoidMethod(c, mid, jargs);
          if (env->ExceptionCheck()) env->ExceptionDescribe();
          else ::printf("tipos: %s.main() ok\n", app_class);
        }
      }
    }
    jclass math = env->FindClass("java/lang/Math");
    if (math != nullptr) {
      jmethodID abs_id = env->GetStaticMethodID(math, "abs", "(I)I");
      if (abs_id != nullptr) {
        jint v = env->CallStaticIntMethod(math, abs_id, (jint)-7);
        ::printf("tipos: Math.abs(-7) = %d\n", (int)v);
      } else {
        ::printf("tipos: GetStaticMethodID(Math.abs) falhou\n");
      }
    } else {
      ::printf("tipos: FindClass(java/lang/Math) falhou\n");
    }
  }
  tipos_abi::exit(0);
}
