# TipOS :: nativos do java.base (fase de link do libjvm estatico).
# O libjvm real deixa os simbolos JNI indefinidos (resolvidos de
# libjava.so em runtime); no nosso link estatico, compilamos tudo junto.
# Headers JNI gerados por javac -h sobre java.base do src.zip do JDK 26:
#   ./userland-tipos/hotspot/scripts/gen-jniheaders.sh
#   make -f userland-tipos/hotspot/javabase.mk
#
# Mesmo esquema do BataraOS (hotspot/javabase.mk), com a ABI do TipOS.

JDK_SRC ?= $(HOME)/opt/jdk26u-tipos
JB      := $(JDK_SRC)/src/java.base
HS      := $(JDK_SRC)/src/hotspot
REPO    := userland-tipos/hotspot
OUT     := build/javabase
OBJ     := $(OUT)/objs
CC      ?= gcc
CXX     ?= g++

JBINC := -I$(OUT)/jniheaders -I$(JB)/share/native/include \
         -I$(JB)/unix/native/include -I$(JB)/share/native/libjava \
         -I$(JB)/share/native/libjimage -I$(JB)/share/native/libzip \
         -I$(JB)/share/native/libnio -I$(JB)/share/native/libnet \
         -I$(JB)/unix/native/libjava -I$(JB)/unix/native/libnio \
         -I$(JB)/unix/native/libnet \
         -I$(HS)/share/include -Ibuild/hotspot/gensrc \
         -I$(HS)/os/tipos/include

CFLAGS := -O2 -g -fno-strict-aliasing -fno-stack-protector -fno-omit-frame-pointer \
          -DTIPOS -DAMD64 -D_LP64 -D_LITTLE_ENDIAN -DVM_LITTLE_ENDIAN \
          -fvisibility=hidden \
          -DARCHPROPNAME='"amd64"' \
          -DVERSION_MAJOR=26 -DVERSION_MINOR=0 -DVERSION_SECURITY=2 \
          -DVERSION_PATCH=1 -DVERSION_PRE='""' -DVERSION_BUILD=1 \
          -DVERSION_OPT='""' -DVERSION_DATE='""' \
          -DVERSION_STRING='"26.0.2.1"' -DVERSION_SHORT='"26"' \
          -DVERSION_COMPANY='"TipOS"' \
          -include $(REPO)/os_tipos/tipos_libc_shim.hpp $(JBINC)
CXXFLAGS := $(CFLAGS) -std=c++17 -fno-rtti -fno-exceptions -fno-threadsafe-statics

LIBS := libjava libjimage libverify libzip libnio libnet

# zlib embutida (a libzip do jdk26u traz a zlib 1.3.1 em libzip/zlib).
ZLIB_SRCS := $(wildcard $(JB)/share/native/libzip/zlib/*.c)

SRCS_C := $(foreach l,$(LIBS),$(wildcard $(JB)/share/native/$(l)/*.c) $(wildcard $(JB)/unix/native/$(l)/*.c)) \
          $(ZLIB_SRCS)
SRCS_CPP := $(foreach l,$(LIBS),$(wildcard $(JB)/share/native/$(l)/*.cpp) $(wildcard $(JB)/unix/native/$(l)/*.cpp))

OBJS := $(patsubst $(JB)/%.c,$(OBJ)/%.o,$(SRCS_C)) \
        $(patsubst $(JB)/%.cpp,$(OBJ)/%.o,$(SRCS_CPP))

# Tabela estatica nome->ponteiro dos simbolos globais: sem dlsym, o
# NativeLookup do HotSpot consulta essa tabela via os::dll_lookup.
GEN     := $(OUT)/gen
JNI_TBL := $(GEN)/jni_native_table.o

.PHONY: all
all: $(OBJS) $(JNI_TBL)
	ar rcs $(OUT)/libjavabase.a $(OBJS) $(JNI_TBL)
	@echo "javabase: $(words $(OBJS)) objetos -> $(OUT)/libjavabase.a"

$(GEN)/jni_native_table.cpp: $(OBJS) $(REPO)/scripts/gen-jni-native-table.py
	@mkdir -p $(dir $@)
	python3 $(REPO)/scripts/gen-jni-native-table.py $@ $(OBJS)

$(JNI_TBL): $(GEN)/jni_native_table.cpp
	@mkdir -p $(dir $@)
	$(CXX) $(CXXFLAGS) -c -o $@ $<

$(OBJ)/%.o: $(JB)/%.c
	@mkdir -p $(dir $@)
	$(CC) $(CFLAGS) $(JNILoad) -c -o $@ $<

$(OBJ)/%.o: $(JB)/%.cpp
	@mkdir -p $(dir $@)
	$(CXX) $(CXXFLAGS) $(JNILoad) -c -o $@ $<

# JNI_OnLoad e por-library no build real (cada .so); no link estatico,
# renomear p/ nao colidir (o launcher chama o do libjava).
$(OBJ)/share/native/libjava/%.o: JNILoad := -DJNI_OnLoad=JNI_OnLoad_libjava
$(OBJ)/unix/native/libjava/%.o:  JNILoad := -DJNI_OnLoad=JNI_OnLoad_libjava
$(OBJ)/share/native/libjimage/%.o: JNILoad := -DJNI_OnLoad=JNI_OnLoad_libjimage
$(OBJ)/share/native/libverify/%.o: JNILoad := -DJNI_OnLoad=JNI_OnLoad_libverify
$(OBJ)/share/native/libzip/%.o:    JNILoad := -DJNI_OnLoad=JNI_OnLoad_libzip
$(OBJ)/share/native/libnio/%.o:    JNILoad := -DJNI_OnLoad=JNI_OnLoad_libnio
$(OBJ)/unix/native/libnio/%.o:     JNILoad := -DJNI_OnLoad=JNI_OnLoad_libnio
$(OBJ)/share/native/libnet/%.o:    JNILoad := -DJNI_OnLoad=JNI_OnLoad_libnet
$(OBJ)/unix/native/libnet/%.o:     JNILoad := -DJNI_OnLoad=JNI_OnLoad_libnet
