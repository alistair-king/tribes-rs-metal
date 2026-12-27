// New RSA keys, made by the system.
#include <Security/Security.h>
#include <string.h>

// Fills `out` with the key as PKCS #1 lays it out. The result is its length, or
// 0 if that failed.
size_t new_rsa_key(int bits, uint8_t *out, size_t most) {
    size_t length = 0;
    CFNumberRef size = CFNumberCreate(NULL, kCFNumberIntType, &bits);
    const void *names[] = {kSecAttrKeyType, kSecAttrKeySizeInBits};
    const void *values[] = {kSecAttrKeyTypeRSA, size};
    CFDictionaryRef wish = CFDictionaryCreate(NULL, names, values, 2,
        &kCFTypeDictionaryKeyCallBacks, &kCFTypeDictionaryValueCallBacks);
    SecKeyRef key = SecKeyCreateRandomKey(wish, NULL);
    CFDataRef data = key ? SecKeyCopyExternalRepresentation(key, NULL) : NULL;
    if (data && (size_t)CFDataGetLength(data) <= most) {
        length = CFDataGetLength(data);
        memcpy(out, CFDataGetBytePtr(data), length);
    }
    if (data) CFRelease(data);
    if (key) CFRelease(key);
    CFRelease(wish);
    CFRelease(size);
    return length;
}
