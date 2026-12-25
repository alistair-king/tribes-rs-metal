// Plays what src/engine/speaker.rs lists. The layouts match that file.
#include <stddef.h>
#include <stdint.h>

typedef struct {
    uint32_t id, clip, endless;
    float since, gain, pan;
} SoundVoice;
_Static_assert(sizeof(SoundVoice) == 24, "Voice layout");
typedef struct {
    uint32_t id, size;
    const uint8_t *wav;
} SoundClip;
typedef struct {
    const SoundVoice *voices;
    size_t voiceCount;
    const SoundClip *clips;
    size_t clipCount;
    const uint8_t *track;
    size_t trackSize;
    // Number and volume of the music. 0 is silence.
    uint32_t music;
    float volume;
    float water, stone, hall;
    uint32_t unused;
} SoundFrame;
_Static_assert(sizeof(SoundFrame) == 72, "Sound layout");

#ifdef __OBJC__
#import <AVFoundation/AVFoundation.h>
@interface Speaker : NSObject <AVAudioPlayerDelegate>
// Called on the main thread when music ends by itself.
@property(copy) void (^musicEnded)(void);
- (void)play:(const SoundFrame *)frame;
- (void)stop;
// For tests: whether the mixer can work here, and how many voices play.
- (void)mute;
@property(readonly) BOOL works;
@property(readonly) NSUInteger playing;
@end
#endif
