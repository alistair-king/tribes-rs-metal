#include <limits.h>
#include <stdlib.h>
#include <zlib.h>

// With `cut`, input that ends too early gives what was there and Z_BUF_ERROR.
// Caller releases successful output with free(). One extra byte distinguishes
// exact-limit streams from oversized output, even for a zero-length payload.
int inflate_one(const unsigned char *src, unsigned len, unsigned limit,
                int cut, unsigned char **output, unsigned *written, unsigned *consumed) {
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
        if (status == Z_STREAM_END || (cut && status == Z_BUF_ERROR)) {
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

// Caller releases successful output with free().
int deflate_one(const unsigned char *src, unsigned len, unsigned char **output, unsigned *written) {
    z_stream z = {0};
    if (deflateInit2(&z, Z_DEFAULT_COMPRESSION, Z_DEFLATED, -MAX_WBITS, 8, Z_DEFAULT_STRATEGY) != Z_OK)
        return Z_MEM_ERROR;
    unsigned long cap = deflateBound(&z, len);
    unsigned char *buf = cap <= UINT_MAX ? malloc(cap) : NULL;
    int status = Z_MEM_ERROR;
    if (buf) {
        z.next_in = (Bytef *)src;
        z.avail_in = len;
        z.next_out = buf;
        z.avail_out = (unsigned)cap;
        status = deflate(&z, Z_FINISH);
    }
    if (status == Z_STREAM_END) {
        *output = buf;
        *written = z.total_out;
    } else {
        free(buf);
    }
    deflateEnd(&z);
    return status;
}
