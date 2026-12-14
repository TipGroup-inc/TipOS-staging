// OvsbOS ORRA - Wallpaper PNG como fundo da janela raiz do X.
//
// Cliente X minimo (libX11 estatica, musl): decodifica o PNG com
// stb_image e o instala como background pixmap da janela raiz
// (XSetWindowBackgroundPixmap + XClearWindow). Diferente do
// /bin/wallpaper (que pinta direto no /dev/fb0 e o X cobre com o
// stipple no proximo repaint), este sobrevive a janelas movendo,
// menus e restart do WM — e o pixmap continua vivo depois que o
// cliente sai (o servidor segura a referencia do background).
//
// Uso: xwallpaper [/caminho.png] [fit|fill|stretch]
//   padrao: /wallpaper.png, modo fill (cobre a tela, corta bordas).
//   Sem DISPLAY ou sem X rodando, sai com erro (nao pinta fb0).
//
// Base 0x31300000 (livre: xinfo 0x31000000, socktest 0x31100000,
// ptytest 0x31200000). Compilado como o xinfo (ver userland/Makefile).

#define STB_IMAGE_IMPLEMENTATION
#include "stb_image.h"

#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <stdint.h>
#include <X11/Xlib.h>
#include <X11/Xutil.h>

int main(int argc, char **argv) {
    const char *path = argc > 1 ? argv[1] : "/wallpaper.png";
    const char *mode = argc > 2 ? argv[2] : "fill"; // fit | fill | stretch
    int w = 0, h = 0, comp = 0;
    unsigned char *img = stbi_load(path, &w, &h, &comp, 4);
    if (!img) {
        printf("xwallpaper: nao decodificou %s (%s)\n", path, stbi_failure_reason());
        return 1;
    }

    Display *dpy = XOpenDisplay(NULL);
    if (!dpy) {
        printf("xwallpaper: sem DISPLAY (X nao esta rodando?)\n");
        stbi_image_free(img);
        return 1;
    }
    int scr = DefaultScreen(dpy);
    Window root = RootWindow(dpy, scr);
    int sw = DisplayWidth(dpy, scr);
    int sh = DisplayHeight(dpy, scr);
    int depth = DefaultDepth(dpy, scr);
    Visual *visual = DefaultVisual(dpy, scr);
    printf("xwallpaper: %s -> %dx%d, tela %dx%d depth %d, modo %s\n",
           path, w, h, sw, sh, depth, mode);

    // Geometria: mesma do /bin/wallpaper (fit/fill/stretch).
    int is_stretch = strcmp(mode, "stretch") == 0;
    double sx = (double)sw / w, sy = (double)sh / h;
    double scale = is_stretch ? 0.0
        : (strcmp(mode, "fill") == 0 ? (sx > sy ? sx : sy) : (sx < sy ? sx : sy));
    int dw = is_stretch ? sw : (int)(w * scale + 0.5);
    int dh = is_stretch ? sh : (int)(h * scale + 0.5);
    int ox = (sw - dw) / 2;
    int oy = (sh - dh) / 2;

    // Converte RGBA -> XImage 32-bit (ZPixmap, depth 24): na ordem
    // little-endian o pixel 0x00RRGGBB fica [B, G, R, 0].
    uint32_t *px = (uint32_t *)malloc((size_t)sw * sh * 4);
    if (!px) {
        printf("xwallpaper: sem memoria\n");
        XCloseDisplay(dpy);
        stbi_image_free(img);
        return 1;
    }
    for (int i = 0; i < sw * sh; i++) px[i] = 0xFF000000u; // fundo preto
    for (int dy = 0; dy < dh; dy++) {
        int dst_y = oy + dy;
        if (dst_y < 0 || dst_y >= sh) continue;
        int src_y = is_stretch ? (int)((double)dy * h / dh) : (int)((double)dy / scale);
        if (src_y < 0) src_y = 0;
        if (src_y >= h) src_y = h - 1;
        for (int dx = 0; dx < dw; dx++) {
            int dst_x = ox + dx;
            if (dst_x < 0 || dst_x >= sw) continue;
            int src_x = is_stretch ? (int)((double)dx * w / dw) : (int)((double)dx / scale);
            if (src_x < 0) src_x = 0;
            if (src_x >= w) src_x = w - 1;
            const unsigned char *p = img + ((size_t)src_y * w + src_x) * 4;
            px[(size_t)dst_y * sw + dst_x] =
                0xFF000000u | ((uint32_t)p[0] << 16) | ((uint32_t)p[1] << 8) | p[2];
        }
    }
    stbi_image_free(img);

    Pixmap pm = XCreatePixmap(dpy, root, (unsigned)sw, (unsigned)sh, (unsigned)depth);
    if (!pm) {
        printf("xwallpaper: XCreatePixmap falhou\n");
        free(px);
        XCloseDisplay(dpy);
        return 1;
    }
    XImage *xi = XCreateImage(dpy, visual, (unsigned)depth, ZPixmap, 0,
                              (char *)px, (unsigned)sw, (unsigned)sh, 32, 0);
    if (!xi) {
        printf("xwallpaper: XCreateImage falhou\n");
        free(px);
        XCloseDisplay(dpy);
        return 1;
    }
    GC gc = XCreateGC(dpy, pm, 0, NULL);
    XPutImage(dpy, pm, gc, xi, 0, 0, 0, 0, (unsigned)sw, (unsigned)sh);
    XFreeGC(dpy, gc);
    // O XImage nao e mais necessario depois do PutImage (os dados ja
    // estao no pixmap); o buffer px pode ser liberado.
    xi->data = NULL;
    XDestroyImage(xi);
    free(px);

    // RetainPermanent: o pixmap do fundo sobrevive ao fim desta conexao
    // (sem isso o X destroi o recurso no disconnect e a raiz volta ao
    // stipple padrao - o fundo "sumia" logo apos instalar).
    XSetCloseDownMode(dpy, RetainPermanent);
    XSetWindowBackgroundPixmap(dpy, root, pm);
    XClearWindow(dpy, root);
    XFlush(dpy);
    printf("xwallpaper: ok, fundo instalado\n");
    // Sai: o pixmap continua vivo como background da raiz.
    XCloseDisplay(dpy);
    return 0;
}
