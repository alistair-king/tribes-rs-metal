// The mixer. Voices go through one bus with the effects for rooms and water.
// Starting and stopping a voice can wait for the audio system, so all of that has a
// queue of its own. Only music stays on the main thread, where it reports its end.
#import "sound.h"

// Every clip becomes this, which most of the original ones already are.
enum { Rate = 22050 };

@interface SpeakerVoice : NSObject {
    @public AVAudioPlayerNode *node;
    uint32_t seen;
}
@end
@implementation SpeakerVoice
@end

// What a SoundFrame says, for later.
@interface SpeakerList : NSObject {
    @public NSData *voices;
    float water, stone, hall;
}
@end
@implementation SpeakerList
@end

@implementation Speaker {
    AVAudioEngine *engine;
    AVAudioMixerNode *bus;
    AVAudioUnitEQ *muffle;
    AVAudioUnitReverb *small, *chamber, *hall;
    AVAudioFormat *mono;
    NSMutableDictionary<NSNumber *, AVAudioPCMBuffer *> *clips;
    NSMutableDictionary<NSNumber *, SpeakerVoice *> *voices;
    NSMutableArray<SpeakerVoice *> *idle;
    AVAudioPlayer *music;
    uint32_t track, turn;
    CFTimeInterval retry;
    float water, stone, large;
    dispatch_queue_t queue;
    // Under @synchronized: the newest list, and files by number.
    SpeakerList *next;
    NSMutableDictionary<NSNumber *, NSData *> *files;
}
- (instancetype)init {
    self = [super init];
    queue = dispatch_queue_create("sound", dispatch_queue_attr_make_with_qos_class(
        DISPATCH_QUEUE_SERIAL, QOS_CLASS_USER_INTERACTIVE, 0));
    files = [NSMutableDictionary new];
    clips = [NSMutableDictionary new];
    voices = [NSMutableDictionary new];
    idle = [NSMutableArray new];
    mono = [[AVAudioFormat alloc] initStandardFormatWithSampleRate:Rate channels:1];
    return self;
}
// Without a device there is no sound. One may be plugged in later.
- (BOOL)start {
    if (engine.running) return YES;
    CFTimeInterval now = CACurrentMediaTime();
    if (now < retry) return NO;
    retry = now + 1;
    // The device has changed, so everything is set up again.
    [self drop];
    engine = [AVAudioEngine new];
    AVAudioMixerNode *output = engine.mainMixerNode;
    double rate = [output outputFormatForBus:0].sampleRate;
    if (rate <= 0) { engine = nil; return NO; }
    bus = [AVAudioMixerNode new];
    muffle = [[AVAudioUnitEQ alloc] initWithNumberOfBands:1];
    muffle.bands[0].filterType = AVAudioUnitEQFilterTypeHighShelf;
    muffle.bands[0].frequency = 1000;
    muffle.bands[0].bypass = NO;
    small = [AVAudioUnitReverb new];
    [small loadFactoryPreset:AVAudioUnitReverbPresetSmallRoom];
    chamber = [AVAudioUnitReverb new];
    [chamber loadFactoryPreset:AVAudioUnitReverbPresetMediumChamber];
    hall = [AVAudioUnitReverb new];
    [hall loadFactoryPreset:AVAudioUnitReverbPresetMediumHall];
    AVAudioFormat *stereo = [[AVAudioFormat alloc] initStandardFormatWithSampleRate:rate channels:2];
    NSArray<AVAudioNode *> *chain = @[bus, muffle, small, chamber, hall];
    for (AVAudioNode *node in chain) [engine attachNode:node];
    for (NSUInteger i = 0; i < chain.count; i++)
        [engine connect:chain[i] to:i + 1 < chain.count ? chain[i + 1] : output format:stereo];
    water = stone = large = -1;
    [self water:0 stone:0 hall:0];
    NSError *error = nil;
    if ([engine startAndReturnError:&error]) return YES;
    NSLog(@"Sound: %@", error);
    engine = nil;
    return NO;
}
- (BOOL)works {
    __block BOOL works;
    dispatch_sync(queue, ^{ works = [self start]; });
    return works;
}
- (void)mute {
    dispatch_sync(queue, ^{ self->engine.mainMixerNode.outputVolume = 0; });
    music.volume = 0;
}
- (NSUInteger)playing {
    __block NSUInteger playing;
    dispatch_sync(queue, ^{ playing = self->voices.count; });
    return playing;
}
- (void)drop {
    for (SpeakerVoice *voice in voices.allValues) [voice->node stop];
    [voices removeAllObjects];
    [idle removeAllObjects];
    [engine stop];
    engine = nil;
}
- (void)stop {
    dispatch_sync(queue, ^{ [self drop]; });
    [music stop];
    music = nil;
}
- (void)water:(float)w stone:(float)s hall:(float)h {
    // Approximates the preset that the original had for water.
    if (w != water) { muffle.bands[0].gain = -30 * w; small.wetDryMix = 30 * w; }
    if (s != stone) chamber.wetDryMix = s * 100;
    if (h != large) hall.wetDryMix = h * 100;
    water = w;
    stone = s;
    large = h;
}
static uint32_t number(const uint8_t *at, int bytes) {
    uint32_t n = 0;
    while (bytes--) n = n << 8 | at[bytes];
    return n;
}
static float sample(const uint8_t *at, uint32_t bytes) {
    return bytes == 1 ? (*at - 128) / 128.f : (int16_t)number(at, 2) / 32768.f;
}
- (AVAudioPCMBuffer *)read:(const uint8_t *)wav size:(uint32_t)size {
    if (size < 12 || memcmp(wav, "RIFF", 4) || memcmp(wav + 8, "WAVE", 4)) return nil;
    uint32_t channels = 0, rate = 0, bytes = 0;
    for (size_t at = 12; at + 8 <= size;) {
        const uint8_t *body = wav + at + 8;
        uint32_t length = MIN(number(wav + at + 4, 4), size - at - 8);
        if (!memcmp(wav + at, "fmt ", 4) && length >= 16) {
            if (number(body, 2) != 1) return nil;
            channels = number(body + 2, 2);
            rate = number(body + 4, 4);
            bytes = number(body + 14, 2) / 8;
        } else if (!memcmp(wav + at, "data", 4)) {
            if (!channels || channels > 2 || rate < 1000 || bytes < 1 || bytes > 2) return nil;
            uint32_t stride = channels * bytes, count = length / stride;
            uint32_t frames = (uint32_t)((uint64_t)count * Rate / rate);
            if (!frames) return nil;
            AVAudioPCMBuffer *clip = [[AVAudioPCMBuffer alloc] initWithPCMFormat:mono frameCapacity:frames];
            clip.frameLength = frames;
            float *out = clip.floatChannelData[0];
            for (uint32_t i = 0; i < frames; i++) {
                double place = (double)i * rate / Rate;
                uint32_t first = MIN((uint32_t)place, count - 1), second = MIN(first + 1, count - 1);
                float part = place - first, sum = 0;
                for (uint32_t c = 0; c < channels; c++)
                    sum += sample(body + first * stride + c * bytes, bytes) * (1 - part)
                         + sample(body + second * stride + c * bytes, bytes) * part;
                out[i] = sum / channels;
            }
            return clip;
        }
        at += 8 + (size_t)length + (length & 1);
    }
    return nil;
}
// The part of a clip that is left when it was not heard from the start.
- (AVAudioPCMBuffer *)rest:(AVAudioPCMBuffer *)clip after:(float)seconds {
    // Shorter than that is only the time until the next picture.
    if (seconds < 0.25) return clip;
    if (seconds * Rate >= clip.frameLength) return nil;
    AVAudioFrameCount from = seconds * Rate, left = clip.frameLength - from;
    if (!left) return nil;
    AVAudioPCMBuffer *rest = [[AVAudioPCMBuffer alloc] initWithPCMFormat:mono frameCapacity:left];
    rest.frameLength = left;
    memcpy(rest.floatChannelData[0], clip.floatChannelData[0] + from, left * sizeof(float));
    return rest;
}
- (SpeakerVoice *)begin:(const SoundVoice *)v {
    AVAudioPCMBuffer *clip = clips[@(v->clip)];
    if (clip && !v->endless) clip = [self rest:clip after:v->since];
    if (!clip) return nil;
    SpeakerVoice *voice = idle.lastObject;
    if (voice) [idle removeLastObject];
    else {
        voice = [SpeakerVoice new];
        voice->node = [AVAudioPlayerNode new];
        [engine attachNode:voice->node];
        [engine connect:voice->node to:bus format:mono];
    }
    voice->node.volume = v->gain;
    voice->node.pan = v->pan;
    [voice->node scheduleBuffer:clip atTime:nil
                        options:v->endless ? AVAudioPlayerNodeBufferLoops : 0 completionHandler:nil];
    [voice->node play];
    voices[@(v->id)] = voice;
    return voice;
}
- (void)play:(const SoundFrame *)f {
    [self playMusic:f];
    SpeakerList *list = [SpeakerList new];
    list->voices = [NSData dataWithBytes:f->voices length:f->voiceCount * sizeof(SoundVoice)];
    list->water = f->water;
    list->stone = f->stone;
    list->hall = f->hall;
    @synchronized (self) {
        for (size_t i = 0; i < f->clipCount; i++)
            files[@(f->clips[i].id)] = [NSData dataWithBytes:f->clips[i].wav length:f->clips[i].size];
        // A list that still waits is out of date. Every list has all voices.
        BOOL waits = next != nil;
        next = list;
        if (waits) return;
    }
    dispatch_async(queue, ^{ @autoreleasepool { [self follow]; } });
}
- (void)follow {
    SpeakerList *list;
    NSDictionary<NSNumber *, NSData *> *new;
    @synchronized (self) {
        list = next;
        next = nil;
        new = files;
        files = [NSMutableDictionary new];
    }
    for (NSNumber *id in new) {
        AVAudioPCMBuffer *clip = [self read:new[id].bytes size:(uint32_t)new[id].length];
        if (clip) clips[id] = clip;
    }
    if (![self start]) return;
    [self water:list->water stone:list->stone hall:list->hall];
    turn++;
    const SoundVoice *all = list->voices.bytes;
    for (size_t i = 0; i < list->voices.length / sizeof(SoundVoice); i++) {
        const SoundVoice *v = all + i;
        SpeakerVoice *voice = voices[@(v->id)] ?: [self begin:v];
        if (!voice) continue;
        voice->seen = turn;
        if (voice->node.volume != v->gain) voice->node.volume = v->gain;
        if (voice->node.pan != v->pan) voice->node.pan = v->pan;
    }
    for (NSNumber *id in voices.allKeys) {
        SpeakerVoice *voice = voices[id];
        if (voice->seen == turn) continue;
        [voice->node stop];
        [idle addObject:voice];
        [voices removeObjectForKey:id];
    }
}
- (void)playMusic:(const SoundFrame *)f {
    if (f->music != track) {
        track = f->music;
        [music stop];
        music = nil;
        if (f->trackSize) {
            NSError *error = nil;
            music = [[AVAudioPlayer alloc] initWithData:[NSData dataWithBytes:f->track length:f->trackSize] error:&error];
            if (!music) NSLog(@"Music: %@", error);
            music.delegate = self;
            music.volume = f->volume;
            [music play];
        }
    }
    if (music && music.volume != f->volume) music.volume = f->volume;
}
- (void)audioPlayerDidFinishPlaying:(AVAudioPlayer *)player successfully:(BOOL)well {
    if (player == music && self.musicEnded) self.musicEnded();
}
@end

// For tests: play one list for a moment, without being heard, and say how many
// voices it started. -1 means that there is no device.
int sound_check(const SoundFrame *f) {
    @autoreleasepool {
        Speaker *speaker = [Speaker new];
        if (!speaker.works) return -1;
        [speaker mute];
        [speaker play:f];
        int playing = (int)speaker.playing;
        [speaker stop];
        return playing;
    }
}
