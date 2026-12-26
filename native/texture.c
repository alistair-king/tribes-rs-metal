#include <CoreGraphics/CoreGraphics.h>
#include <ImageIO/ImageIO.h>
#include <pthread.h>
#include <string.h>

// Decode into a caller-sized RGBA buffer without requiring a window or a Metal device.
int decode_rgba(const unsigned char *bytes, size_t size, unsigned char *rgba, size_t width, size_t height, size_t stride) {
    CFDataRef data = CFDataCreateWithBytesNoCopy(NULL, bytes, size, kCFAllocatorNull);
    if (!data) return 0;
    CGImageSourceRef source = CGImageSourceCreateWithData(data, NULL);
    CFRelease(data);
    if (!source) return 0;
    CGImageRef image = CGImageSourceCreateImageAtIndex(source, 0, NULL);
    CFRelease(source);
    if (!image) return 0;
    int ok = 0;
    if (CGImageGetWidth(image) <= 1024 && CGImageGetHeight(image) <= 1024) {
        CGColorSpaceRef space = CGColorSpaceCreateWithName(kCGColorSpaceSRGB);
        CGContextRef ctx = CGBitmapContextCreate(rgba, width, height, 8, stride, space,
            kCGImageAlphaPremultipliedLast | kCGBitmapByteOrder32Big);
        CGColorSpaceRelease(space);
        if (ctx) {
            CGContextDrawImage(ctx, CGRectMake(0, 0, width, height), image);
            CGContextRelease(ctx);
            ok = 1;
        }
    }
    CGImageRelease(image);
    return ok;
}

static CGImageRef first_image(const unsigned char *bytes, size_t size) {
    CFDataRef data = CFDataCreateWithBytesNoCopy(NULL, bytes, (CFIndex)size, kCFAllocatorNull);
    CGImageSourceRef source = data ? CGImageSourceCreateWithData(data, NULL) : NULL;
    if (data) CFRelease(data);
    CGImageRef image = source ? CGImageSourceCreateImageAtIndex(source, 0, NULL) : NULL;
    if (source) CFRelease(source);
    return image;
}

int picture_size(const unsigned char *bytes, size_t size, unsigned *width, unsigned *height) {
    CGImageRef image = first_image(bytes, size);
    if (!image) return 0;
    size_t w = CGImageGetWidth(image), h = CGImageGetHeight(image);
    CGImageRelease(image);
    if (!w || !h || w > 4096 || h > 4096) return 0;
    *width = (unsigned)w;
    *height = (unsigned)h;
    return 1;
}

// Decode at the size picture_size gave, with colour that is not multiplied by
// alpha. Transparent pixels keep their colour where the file allows it.
int picture_decode(const unsigned char *bytes, size_t size, unsigned char *rgba, size_t width, size_t height) {
    CGImageRef image = first_image(bytes, size);
    if (!image) return 0;
    int ok = 0;
    if (CGImageGetWidth(image) == width && CGImageGetHeight(image) == height) {
        CGImageAlphaInfo alpha = CGImageGetAlphaInfo(image);
        CFDataRef raw = NULL;
        if (alpha == kCGImageAlphaLast && CGImageGetBitsPerComponent(image) == 8 && CGImageGetBitsPerPixel(image) == 32 &&
            (CGImageGetBitmapInfo(image) & kCGBitmapByteOrderMask) != kCGBitmapByteOrder32Little)
            raw = CGDataProviderCopyData(CGImageGetDataProvider(image));
        size_t row = CGImageGetBytesPerRow(image);
        if (raw && (size_t)CFDataGetLength(raw) >= row * height) {
            for (size_t y = 0; y < height; y++) memcpy(rgba + y * width * 4, CFDataGetBytePtr(raw) + y * row, width * 4);
            ok = 1;
        } else {
            // Its own colour space keeps the values the artist stored.
            CGColorSpaceRef own = CGImageGetColorSpace(image);
            if (own && CGColorSpaceGetModel(own) == kCGColorSpaceModelIndexed) own = CGColorSpaceGetBaseColorSpace(own);
            CGColorSpaceRef space = own && CGColorSpaceGetModel(own) == kCGColorSpaceModelRGB
                ? CGColorSpaceRetain(own) : CGColorSpaceCreateWithName(kCGColorSpaceSRGB);
            memset(rgba, 0, width * height * 4);
            CGContextRef context = CGBitmapContextCreate(rgba, width, height, 8, width * 4, space,
                (CGBitmapInfo)kCGImageAlphaPremultipliedLast | kCGBitmapByteOrder32Big);
            CGColorSpaceRelease(space);
            if (context) {
                CGContextDrawImage(context, CGRectMake(0, 0, width, height), image);
                CGContextRelease(context);
                for (size_t i = 0; i < width * height * 4; i += 4) {
                    unsigned a = rgba[i + 3];
                    for (int c = 0; a && a < 255 && c < 3; c++) {
                        unsigned v = (rgba[i + c] * 255u + a / 2) / a;
                        rgba[i + c] = (unsigned char)(v > 255 ? 255 : v);
                    }
                }
                ok = 1;
            }
        }
        if (raw) CFRelease(raw);
    }
    CGImageRelease(image);
    return ok;
}

// Give this thread the cores that save power, unless nothing else needs the fast ones.
void work_quietly(void) { pthread_set_qos_class_self_np(QOS_CLASS_UTILITY, 0); }
