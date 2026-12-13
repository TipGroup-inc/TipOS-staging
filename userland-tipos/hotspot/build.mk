# TipOS :: build freestanding do HotSpot (libjvm) - milestone 1/2.
# Mesmo esquema do BataraOS: standalone, sem autoconf do OpenJDK.
#
#   cp -a ~/opt/jdk26u ~/opt/jdk26u-tipos         # arvore separada
#   ./userland-tipos/hotspot/patches/setup-tipos-tree.sh
#   python3 userland-tipos/hotspot/scripts/gen-jvm-srcs.py \
#       ~/opt/jdk26u-tipos/src/hotspot build/hotspot/gensrc build/hotspot/all-srcs.mk
#   make -f userland-tipos/hotspot/build.mk gensrc
#   make -f userland-tipos/hotspot/build.mk wave -k -j4
#   make -f userland-tipos/hotspot/build.mk lib
#
# Feature set: compiler1+2, serial+g1+parallel+epsilon, jvmti/services/
# management/nmt/vm-structs; SEM zgc/shenandoah/jfr/jvmci/cds/aot/zero.

JDK_SRC       ?= $(HOME)/opt/jdk26u-tipos
JAVA_HOME_26  ?= $(wildcard $(HOME)/opt/jdk-26*)
HS      := $(JDK_SRC)/src/hotspot
JB      := $(JDK_SRC)/src/java.base
REPO    := userland-tipos/hotspot
OUT     ?= build/hotspot
GEN     := $(OUT)/gensrc
OBJ     := $(OUT)/objs
CXX     ?= g++
CC      ?= gcc

# Para build fastdebug (asserts do HotSpot):
#   make -f ... OUT=build/hotspot-dbg DEBUGFLAGS='-DASSERT -DDEBUG' \
#        DEBUG_LEVEL_NAME=fastdebug srcs wave -j4
DEBUGFLAGS       ?= -DPRODUCT -DNDEBUG
DEBUG_LEVEL_NAME ?= release

# No fastdebug (-DASSERT) o adlc e os fontes gerados também são de debug:
# o adlc decide pelo próprio #ifdef PRODUCT o que emitir.
ifneq ($(findstring -DASSERT,$(DEBUGFLAGS)),)
ADLC_DEFS   :=
ADFILE_DEFS :=
else
ADLC_DEFS   := -DPRODUCT -DNDEBUG
ADFILE_DEFS := -DPRODUCT -DNDEBUG
endif

DEFS := -DTIPOS -DAMD64 -D_LP64 -DVM_LITTLE_ENDIAN $(DEBUGFLAGS) -D_GNU_SOURCE \
        -DTARGET_ARCH_x86 -DTARGET_OS_tipos -DTARGET_COMPILER_gcc \
        -DINCLUDE_SUFFIX_OS=_tipos -DINCLUDE_SUFFIX_CPU=_x86 \
        -DINCLUDE_SUFFIX_COMPILER=_gcc \
        -DCOMPILER1 -DCOMPILER2 \
        -DINCLUDE_ZGC=0 -DINCLUDE_SHENANDOAHGC=0 \
        -DINCLUDE_JFR=0 -DINCLUDE_JVMCI=0 -DINCLUDE_AOT=0 -DINCLUDE_CDS=0 \
        -DHOTSPOT_LIB_ARCH='"amd64"' -DHOTSPOT_VM_DISTRO='"TipOS"' \
        -DVMTYPE='"TipOS"' \
        -DVERSION_FEATURE=26 -DVERSION_INTERIM=0 -DVERSION_UPDATE=2 \
        -DVERSION_PATCH=1 -DVERSION_EXTRA1=0 -DVERSION_EXTRA2=0 \
        -DVERSION_EXTRA3=0 -DVERSION_PRE='""' -DVERSION_BUILD=1 \
        -DVERSION_OPT='""' -DVERSION_NUMBER='"26.0.2.1"' \
        -DVERSION_STRING='"26.0.2.1"' -DVERSION_SHORT='"26"' \
        -DVERSION_SPECIFICATION='"26"' -DVERSION_DATE='""' \
        -DVERSION_SUFFIX='""' -DVENDOR_VERSION_STRING='"TipOS"' \
        -DVERSION_CLASSFILE_MAJOR=70 -DVERSION_CLASSFILE_MINOR=0 \
        -DHOTSPOT_VERSION_STRING='"26.0.2.1"' -DDEBUG_LEVEL='"$(DEBUG_LEVEL_NAME)"' \
        -DCPU='"amd64"' -DHOTSPOT_BUILD_TIME='"2026"' -DJVM_VARIANT='"tipos"'

CXXFLAGS := -std=c++17 -O2 -g \
  -fno-rtti -fno-exceptions -fvisibility=hidden -fno-strict-aliasing \
  -fno-omit-frame-pointer -fno-lifetime-dse -ffp-contract=off \
  -fno-stack-protector -fno-threadsafe-statics -MMD -MP \
  -fno-tree-loop-distribute-patterns \
  -include $(REPO)/os_tipos/tipos_libc_shim.hpp $(DEFS)

INC := -I$(HS)/share -I$(HS)/share/include -I$(HS)/cpu/x86 \
       -I$(HS)/os/tipos -I$(HS)/os/tipos/include -I$(HS)/os_cpu/tipos_x86 \
       -I$(JB)/share/native/include -I$(JB)/unix/native/include \
       -I$(JB)/share/native/libjimage -I$(GEN)

# ---- fontes gerados ----
.PHONY: gensrc wave lib srcs one
gensrc: $(GEN)/classfile_constants.h $(GEN)/jvmtifiles/jvmti.h \
        $(GEN)/jvmtifiles/jvmtiEnv.hpp $(GEN)/jvmtifiles/jvmtiEnter.cpp \
        $(GEN)/jvmtifiles/jvmtiEnterTrace.cpp $(GEN)/adfiles/ad_x86.cpp \
        $(GEN)/jfrfiles/jfrEventIds.hpp

srcs:
	python3 $(REPO)/scripts/gen-jvm-srcs.py $(HS) $(GEN) $(OUT)/all-srcs.mk

$(GEN)/classfile_constants.h: $(JB)/share/native/include/classfile_constants.h.template
	@mkdir -p $(GEN)
	sed -e 's/@@VERSION_CLASSFILE_MAJOR@@/70/' -e 's/@@VERSION_CLASSFILE_MINOR@@/0/' $< > $@

$(GEN)/jvmtifiles/jvmti.h: $(HS)/share/prims/jvmti.xml $(HS)/share/prims/jvmtiH.xsl
	@mkdir -p $(GEN)/jvmtifiles
	xsltproc --nonet --param majorversion 26 -o $@ $(HS)/share/prims/jvmtiH.xsl $<

$(GEN)/jvmtifiles/jvmtiEnv.hpp: $(HS)/share/prims/jvmti.xml $(HS)/share/prims/jvmtiHpp.xsl
	@mkdir -p $(GEN)/jvmtifiles
	xsltproc --nonet --param majorversion 26 -o $@ $(HS)/share/prims/jvmtiHpp.xsl $<

$(GEN)/jvmtifiles/jvmtiEnter.cpp: $(HS)/share/prims/jvmti.xml $(HS)/share/prims/jvmtiEnter.xsl
	@mkdir -p $(GEN)/jvmtifiles
	xsltproc --nonet --param majorversion 26 --param interface "'jvmti'" -o $@ $(HS)/share/prims/jvmtiEnter.xsl $<

$(GEN)/jvmtifiles/jvmtiEnterTrace.cpp: $(HS)/share/prims/jvmti.xml $(HS)/share/prims/jvmtiEnter.xsl
	@mkdir -p $(GEN)/jvmtifiles
	xsltproc --nonet --param majorversion 26 --param interface "'jvmti'" --param trace "'Trace'" -o $@ $(HS)/share/prims/jvmtiEnter.xsl $<

# Headers do JFR: o thread.cpp os inclui mesmo com INCLUDE_JFR=0.
$(GEN)/jfrfiles/jfrEventIds.hpp: $(HS)/share/jfr/metadata/metadata.xml
	@mkdir -p $(GEN)/jfrfiles $(OUT)/tools/jfrclasses
	$(JAVA_HOME_26)/bin/javac -d $(OUT)/tools/jfrclasses \
	  $$(find $(JDK_SRC)/make/src/classes/build/tools/jfr -name '*.java')
	$(JAVA_HOME_26)/bin/java -cp $(OUT)/tools/jfrclasses build.tools.jfr.GenerateJfrFiles \
	  --mode headers --xml $< --xsd $(HS)/share/jfr/metadata/metadata.xsd \
	  --output $(GEN)/jfrfiles

$(OUT)/tools/adlc: $(wildcard $(HS)/share/adlc/*.cpp) $(HS)/share/opto/opcodes.cpp
	@mkdir -p $(OUT)/tools
	$(CXX) -std=c++17 -fno-exceptions -O2 -DLINUX -DAMD64 -D_LP64 $(ADLC_DEFS) \
	  -I$(HS)/share -o $@ $(HS)/share/adlc/*.cpp $(HS)/share/opto/opcodes.cpp

$(OUT)/support/all-ad-src.ad: $(HS)/cpu/x86/x86.ad $(HS)/cpu/x86/gc/g1/g1_x86_64.ad
	@mkdir -p $(OUT)/support
	awk '{ if (CUR_FN != FILENAME) { CUR_FN=FILENAME; NR_BASE=NR-1; need_lineno=1 } \
	  if (need_lineno && $$0 !~ /\/\//) { print "\n\n#line " (NR-NR_BASE) " \"" FILENAME "\""; need_lineno=0 }; print }' $^ > $@

$(GEN)/adfiles/ad_x86.cpp: $(OUT)/tools/adlc $(OUT)/support/all-ad-src.ad
	@mkdir -p $(GEN)/adfiles
	$(OUT)/tools/adlc -D_GNU_SOURCE=1 -DAMD64=1 -D_LP64=1 $(ADLC_DEFS) \
	  $(OUT)/support/all-ad-src.ad \
	  -c$(GEN)/adfiles/ad_x86.cpp -h$(GEN)/adfiles/ad_x86.hpp \
	  -a$(GEN)/adfiles/dfa_x86.cpp -v$(GEN)/adfiles/adGlobals_x86.hpp > $(OUT)/adlc.log 2>&1

# ---- compilacao completa (lista gerada reflete JvmFeatures.gmk) ----
-include $(OUT)/all-srcs.mk

# Fontes nossos (os_tipos/). TODO quando o link cobrar: math
# (tipos_libc_math.cpp) e os stubs de link (link_stubs*.cpp).
OUR_OBJS := $(OBJ)/our/os_tipos.o $(OBJ)/our/os_tipos_extra.o \
            $(OBJ)/our/link_stubs.o \
            $(OBJ)/our/tipos_libc.o $(OBJ)/our/tipos_libc_str.o \
            $(OBJ)/our/tipos_libc_math.o $(OBJ)/our/tipos_libc_ext.o \
            $(OBJ)/our/tipos_setjmp.o $(OBJ)/our/tipos_start.o \
            $(OBJ)/our/tipos_start_asm.o \
            $(OBJ)/our/tipos_x86_64.o $(OBJ)/our/safefetch_tipos_x86_64.o

OBJS := $(FULLSRCS:%.cpp=$(OBJ)/%.o) $(OUR_OBJS)

# Dependências de header (-MMD dos CXXFLAGS): sem isso, mudar um header de
# plataforma NÃO recompila quem o inclui e o wave linka objeto velho,
# baka~ >_< (foi o que escondeu o notify sem wake)
-include $(OBJS:.o=.d)

wave: gensrc $(OBJS)
	@echo "wave: $(words $(OBJS)) objetos"

# um arquivo só, pra depurar a cadeia de includes:
#   make -f ... one FILE=share/runtime/os.cpp
one:
	@mkdir -p $(OUT)/one
	$(CXX) $(CXXFLAGS) $(INC) -c -o $(OUT)/one/one.o $(HS)/$(FILE)

# idem para um fonte NOSSO:
#   make -f ... oneour FILE=os_tipos/os_tipos.cpp
oneour:
	@mkdir -p $(OUT)/one
	$(CXX) $(CXXFLAGS) $(INC) -I$(REPO)/os_tipos -c -o $(OUT)/one/one.o $(REPO)/$(FILE)

# idem para um .c nosso (compila como C):
oneourc:
	@mkdir -p $(OUT)/one
	$(CC) -std=gnu17 -O2 -g -fno-stack-protector -include $(REPO)/os_tipos/tipos_libc_shim.hpp -c -o $(OUT)/one/one.o $(REPO)/$(FILE)

# idem para um .S nosso:
oneours:
	@mkdir -p $(OUT)/one
	$(CC) -c -o $(OUT)/one/one.o $(REPO)/$(FILE)

$(OBJ)/share/%.o: $(HS)/share/%.cpp
	@mkdir -p $(dir $@)
	$(CXX) $(CXXFLAGS) $(INC) -c -o $@ $<

$(OBJ)/cpu/%.o: $(HS)/cpu/%.cpp
	@mkdir -p $(dir $@)
	$(CXX) $(CXXFLAGS) $(INC) -c -o $@ $<

$(OBJ)/os/%.o: $(HS)/os/%.cpp
	@mkdir -p $(dir $@)
	$(CXX) $(CXXFLAGS) $(INC) -c -o $@ $<

$(OBJ)/os_cpu/%.o: $(HS)/os_cpu/%.cpp
	@mkdir -p $(dir $@)
	$(CXX) $(CXXFLAGS) $(INC) -c -o $@ $<

$(OBJ)/gensrc/%.o: $(GEN)/%.cpp
	@mkdir -p $(dir $@)
	$(CXX) $(CXXFLAGS) $(INC) -c -o $@ $<

# Os fontes gerados pelo adlc exigem PRODUCT/NDEBUG (ele mesmo foi gerado
# assim); mesmo no fastdebug eles compilam como produto.
$(OBJ)/gensrc/adfiles/%.o: $(GEN)/adfiles/%.cpp
	@mkdir -p $(dir $@)
	$(CXX) $(CXXFLAGS) $(INC) $(ADFILE_DEFS) -c -o $@ $<

$(OBJ)/our/%.o: $(REPO)/os_tipos/%.cpp
	@mkdir -p $(dir $@)
	$(CXX) $(CXXFLAGS) $(INC) -c -o $@ $<

$(OBJ)/our/%.o: $(REPO)/os_tipos/%.c
	@mkdir -p $(dir $@)
	$(CC) -std=gnu17 -O2 -g -fno-stack-protector -include $(REPO)/os_tipos/tipos_libc_shim.hpp -c -o $@ $<

$(OBJ)/our/%.o: $(REPO)/os_tipos/%.S
	@mkdir -p $(dir $@)
	$(CC) -I$(HS)/os/tipos -c -o $@ $<

lib: wave
	# ar rcs ATUALIZA membros e mantém os antigos: sem apagar, objetos de
	# waves velhos (ex.: os_cpu/batara_x86 da árvore anterior) ficam no
	# arquivo e são linkados por engano, baka~ >_<
	rm -f $(OUT)/libjvm.a
	ar rcs $(OUT)/libjvm.a $(OBJS)
	@echo "$(OUT)/libjvm.a: $(words $(OBJS)) objetos"

# link: monta o executável (entry JNI_CreateJavaVM). Endereço alto por
# enquanto: o carregamento dinâmico do kernel cobre vaddr acima da RAM.
LINK_ADDR ?= 0x26000000
# Link em dois passos: o 1o descobre onde caiu .init_array, o 2o define
# __init_array_start/end (o _start do TipOS roda os construtores estáticos
# do C++ - o loader do kernel não roda .init_array). Os símbolos são
# absolutos e não mudam o layout.
LINKCMD = $(CXX) -nostdlib -static -no-pie -Wl,--build-id=none \
	  -Wl,-Ttext=$(LINK_ADDR) -Wl,-e,_start \
	  -Wl,--whole-archive $(OUT)/libjvm.a -Wl,--no-whole-archive \
	  build/javabase/libjavabase.a \
	  $(shell $(CXX) -print-libgcc-file-name)

link: lib
	$(LINKCMD) -o $(OUT)/libjvm.elf
	@a=$$(readelf -SW $(OUT)/libjvm.elf | awk '/\] \.init_array/{print $$5}'); \
	z=$$(readelf -SW $(OUT)/libjvm.elf | awk '/\] \.init_array/{print $$7}'); \
	if [ -n "$$a" ]; then \
	  end=$$(printf '0x%x' $$((0x$$a + 0x$$z))); \
	  $(LINKCMD) -Wl,--defsym=__init_array_start=0x$$a \
	    -Wl,--defsym=__init_array_end=$$end -o $(OUT)/libjvm.elf; \
	fi
	@echo "link: $(OUT)/libjvm.elf em $(LINK_ADDR) (init_array: $$(readelf -SW $(OUT)/libjvm.elf | awk '/\] \.init_array/{print $$5}'))"
