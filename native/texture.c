#include <CoreGraphics/CoreGraphics.h>
#include <ImageIO/ImageIO.h>

// Decode one fixed-size tile without requiring a window or a Metal device.
int decode_tile(const unsigned char *bytes, size_t size, unsigned char *rgba, size_t edge) {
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
        CGContextRef ctx = CGBitmapContextCreate(rgba, edge, edge, 8, edge*4, space,
            kCGImageAlphaPremultipliedLast | kCGBitmapByteOrder32Big);
        CGColorSpaceRelease(space);
        if (ctx) {
            CGContextDrawImage(ctx, CGRectMake(0, 0, edge, edge), image);
            CGContextRelease(ctx);
            ok = 1;
        }
    }
    CGImageRelease(image);
    return ok;
}

// These armour and weapon PNGs use alpha as an auxiliary channel. Drawing into a
// premultiplied bitmap destroys RGB even on fully opaque surfaces.
int decode_skin(const unsigned char *bytes, size_t size, unsigned char *rgba) {
    CFDataRef data = CFDataCreateWithBytesNoCopy(NULL, bytes, size, kCFAllocatorNull);
    if (!data) return 0;
    CGImageSourceRef source = CGImageSourceCreateWithData(data, NULL);
    CFRelease(data);
    if (!source) return 0;
    CGImageRef image = CGImageSourceCreateImageAtIndex(source, 0, NULL);
    CFRelease(source);
    if (!image) return 0;
    int ok = 0;
    if (CGImageGetWidth(image)==256 && CGImageGetHeight(image)==256 &&
        CGImageGetBitsPerComponent(image)==8 && CGImageGetBitsPerPixel(image)==32 &&
        CGImageGetAlphaInfo(image)==kCGImageAlphaLast && CGImageGetBytesPerRow(image)==1024 &&
        (CGImageGetBitmapInfo(image)&kCGBitmapByteOrderMask)!=kCGBitmapByteOrder32Little) {
        CFDataRef pixels=CGDataProviderCopyData(CGImageGetDataProvider(image));
        if (pixels) {
            if (CFDataGetLength(pixels)==256*256*4) {
                CFDataGetBytes(pixels,CFRangeMake(0,256*256*4),rgba);
                ok=1;
            }
            CFRelease(pixels);
        }
    }
    CGImageRelease(image);
    return ok;
}
