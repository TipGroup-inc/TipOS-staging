/* Smoke test de userland: ELF musl estático que escreve na saída do kernel.
 * O shell_init executa /bin/HELLO no boot; com TIPOS_SMOKE_ELF=1 o
 * build-rootfs.sh instala este binário lá. Ver tools/test-elf-boot.sh. */
#include <unistd.h>

int main(void) {
    static const char msg[] = "TIPOS_ELF_OK\n";
    write(1, msg, sizeof(msg) - 1);
    return 0;
}
