/* sleep minimalista pro init da userland.
 * Chama nanosleep(35) direto: a musl 1.2 usa clock_nanosleep(230) por
 * baixo do capo, e esse ainda nao existe no kernel do TipOS. */
#include <stdlib.h>
#include <sys/syscall.h>
#include <unistd.h>

static long req[2]; /* struct timespec: tv_sec, tv_nsec */

int main(int argc, char **argv)
{
    double s;
    long sec;

    if (argc < 2) return 1;
    s = atof(argv[1]);
    if (s < 0) s = 0;
    sec = (long)s;
    req[0] = sec;
    req[1] = (long)((s - (double)sec) * 1000000000.0);
    if (req[1] >= 1000000000L) req[1] = 999999999L;
    return syscall(SYS_nanosleep, req, 0) < 0 ? 1 : 0;
}
