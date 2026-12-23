#include <stdlib.h>
#include <zlib.h>

// Caller releases successful output with free(). One extra byte distinguishes
// exact-limit streams from oversized output, even for a zero-length payload.
int inflate_one(const unsigned char *src, unsigned len, unsigned limit, int allow_prefix,
                unsigned char **output, unsigned *written, unsigned *consumed) {
    z_stream z = {0};
    z.next_in = (Bytef *)src;
    z.avail_in = len;
    if (inflateInit2(&z, -MAX_WBITS) != Z_OK) return Z_MEM_ERROR;
    unsigned cap = limit < 65536 ? limit + 1 : 65536;
    unsigned char *buf = malloc(cap);
    int status = Z_MEM_ERROR;
    while (buf) {
        z.next_out = buf + z.total_out;
        z.avail_out = cap - z.total_out;
        status = inflate(&z, Z_NO_FLUSH);
        if (z.total_out > limit) { status = Z_BUF_ERROR; break; }
        // Only a stalled decoder with spare output space and no input left
        // can yield a recording prefix. Never recover errors or size overruns.
        int prefix = allow_prefix && status == Z_BUF_ERROR && !z.avail_in &&
                     z.avail_out && z.total_out;
        if (status == Z_STREAM_END || prefix) {
            *output = buf;
            *written = z.total_out;
            *consumed = z.total_in;
            buf = NULL;
            break;
        }
        if (status != Z_OK) break;
        if (!z.avail_out) {
            cap = cap > limit / 2 ? limit + 1 : cap * 2;
            unsigned char *grown = realloc(buf, cap);
            if (!grown) { status = Z_MEM_ERROR; break; }
            buf = grown;
        }
    }
    free(buf);
    inflateEnd(&z);
    return status;
}
