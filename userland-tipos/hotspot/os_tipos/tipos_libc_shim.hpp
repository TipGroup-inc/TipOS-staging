#ifndef TIPOS_LIBC_SHIM_HPP
#define TIPOS_LIBC_SHIM_HPP

// TipOS :: shim libc para HotSpot freestanding.
// Force-included (-include) em toda TU. Os headers hosted provem as
// declaracoes/constantes (compile-time); os simbolos sao resolvidos no
// link pelo tipos_libc.cpp (implementacoes proprias sobre a ABI nativa
// do TipOS: int 0x80, sem a camada Linux).
//
// **Caminho do Codigo:** `userland-tipos/hotspot/os_tipos/tipos_libc_shim.hpp`

#include <stddef.h>
#include <stdint.h>
#include <limits.h>
#include <errno.h>
#include <fcntl.h>
#include <unistd.h>
#include <dirent.h>
#include <signal.h>
#include <netdb.h>
#include <sys/socket.h>
#include <stdlib.h>
#include <string.h>
#include <sys/stat.h>
#include <sys/types.h>

#endif // TIPOS_LIBC_SHIM_HPP
