#import <AVFoundation/AVFoundation.h>
#import "room.h"

// Vertical focal length in half-screen heights, shared by Metal and the HUD.
enum { TargetReports=6 };
typedef struct {
    float position[3];
    unsigned image;
    unsigned char color[4];
    unsigned modulated, distance;
    char name[32];
} Objective;
_Static_assert(sizeof(Objective)==60, "Objective ABI");
static const float eyeScale = 1.45f, chaseScale = 1.18f;

typedef struct {
    unsigned char baseline, height, fill[4], colors[3][3], digits[10][7];
} CounterFont;
typedef struct {
    float margin[2], extent[2], background[2], highlight[2], icon[2], ammo[2], spacing, opacity;
    unsigned textures[3], count;
    struct { unsigned icon; int ammo; unsigned active; } rows[11];
} WeaponPanel;
typedef struct {
    float margin[2], extent[2], icon[2], iconSize[2], text[2], textSize[2];
    unsigned background, count;
} BackpackPanel;
typedef struct { float volume, pan; unsigned looping, start; } EmitterFrame;
typedef struct { const unsigned char *bytes; size_t len; float volume; unsigned looping, event, weapon; } Asset;
typedef struct {
    float eye[3]; unsigned pilot; float pilotLook[2], pilotRight[3]; unsigned remote; float remoteView[6], look[2]; float speed, energy;
    int grounded, jetting;
    float pitch, health, cooldown, respawn;
    unsigned ammo, events;
    unsigned weapon, unarmed;
    float cycle, flashStrength, effects[40][8];
    const float *fragments;
    size_t fragmentCount;
    const float *casingInstances;
    size_t casingCount;
    float tracers[51][8];
    float targets[12][12];
    unsigned targetCount, placed, lastClass;
    float lastDamage, lastHealth;
    unsigned targetMode, returnFire, motionSensors, disarmed, friendly, targetPacks[12], targetWeapons[12];
    float shotVolume[TargetReports], travel[12];
    struct { float bones[36][8]; unsigned count; } poses[12];
    float muzzles[12][8];
    float targetJets[12][2][11][4], targetRepairs[12][8];
    const float *smoke[20+8*4+4+7+2+2+2];
    size_t smokeCount[20+8*4+4+7+2+2+2];
    float launcherPoses[13][3][8];
    float mortarPhases[2];
    unsigned stateSound, weaponKey, elfSound; float elfEnergy, targetRange; unsigned missileStatus, clientTones;
    float throwGain, throwPan, burnGain, burnPan; unsigned flareVoice;
    float deployment[120][8];
    unsigned nexusLayers[4];
    unsigned hiddenPickups[8];
    unsigned vehicleVoices[4]; float vehicleMix[4][2];
    unsigned flightVoices[5]; float flightMix[5][2];
    float whiteout, damageFlash; unsigned flashVoice; float flashGain, flashPan;
    unsigned handCount; float handItems[32][8];
    unsigned concussionCount; float concussionWaves[32][4];
    unsigned turretCount; float turretWaves[32][4];
    float projectileAudio[18], projectilePan[18], reportPan[TargetReports], generatorGain, generatorPan, sensorGain, sensorPan;
    unsigned stepPair, landing, splash;
    float rooms[2], immersion;
    unsigned ambientSlot;
    float ambientGain, breath;
    const EmitterFrame *emitters;
    unsigned disabledGenerators, destroyedGenerators;
    float generator[3];
    int repairTarget;
    float repairDistance, repairFraction, repairMotion[2];
    float stationPose[5][4];
    const float *stationFX;
    size_t stationCount;
    uint32_t activeRepair, queuedRepair, activeLoadout, queuedLoadout;
    uint32_t stationStatus, stationActivated;
    uint32_t stationLightWords, stationLights[512];
    uint8_t jointDamage[120], padDamage[4096];
    uint32_t alarmWords, interiorAlarms[256];
    uint32_t generatorDamageFrames;
    float generatorHum[8][2];
    struct {
        float camera[3], reticleDrop, tilt, beam[2][4], body[12];
        struct { float bones[36][8]; unsigned count; } pose;
        float jets[2][11][4];
    } chase;
    unsigned jamming, cloakActive, cloaked;
    unsigned shieldActive;
    float shieldFlash;
    unsigned wornPack, packIcon;
    WeaponPanel weaponPanel, inventoryPanel;
    BackpackPanel backpackPanel;
    unsigned aimRect[4]; const unsigned char *aimPixels;
    float deployIndicator[6];
    unsigned packDown, pickedUpPack, throwSound, dropKind[32], droppedCount;
    float drops[32][4], dropYaw[32];
    unsigned deployedNetwork, armourOrder;
    float sensorStatus[3];
    unsigned cameraVoice; float cameraGain, cameraPan; unsigned cameraCount; float cameras[64][12];
    unsigned satchelLinked; float satchel[12]; unsigned mineCount; float mines[32][12];
    unsigned beaconCount; float beacons[64][12]; unsigned beaconHud[64];
    unsigned sentryCount[4]; float sentryPose[4][128][8]; float sentries[4][64][12];
    unsigned sensorCount[3], ping, charges, contacts;
    float sensors[3][32][12];
    const unsigned char *ctfVoice;
    size_t ctfVoiceLen;
    float ctfMix[2];
    const unsigned char *hudSound;
    size_t hudSoundLen;
    char hudLine[256];
    unsigned chatAction,chatKey,teamChatKey,chatEditing,viewportWidth,chatRect[4]; const unsigned char *chatPixels;
    float flagGauge[5];
    float spawnLook[2];
    unsigned clusterRect[4]; const unsigned char *clusterPixels;
    unsigned clockRect[4]; const unsigned char *clockPixels;
    unsigned objectiveRect[4]; const unsigned char *objectivePixels, *scorePixels;
    unsigned continueButton[4];
    const unsigned char *buttonSound;
    size_t buttonSoundLen;
    float buttonVolume;
    unsigned debriefClick[3]; // one-based canvas coordinates, 0 press, 1 drag, 2 hover
    unsigned short messageKey[16]; // UTF-16 keyboard event, zero padded
    int debriefScroll[3]; // canvas x, y, signed rows toward the top
    Objective objectives[4];
} PlayerFrame;

// PLAYER_PATHS, ground sounds, seven flight loops, eleven impacts, generator destruction, repair clips, hum, station activation, pack throw, pickup, cloak, sensor deployment and destruction, jammer and shield, then image states.
enum { DeathCry, JetLoop, SkiLoop, LandingStart, FootStart=LandingStart+4,
       SplashStart=FootStart+7*2, BreathLoop=SplashStart+4, FlightStart=BreathLoop+1,
       ImpactStart=FlightStart+7, GeneratorBlast=ImpactStart+11, RepairOn, RepairUse, GeneratorHum, StationActivate, PackThrow, PackPickup, CloakLoop, MotionDeploy, PulseDeploy, SensorBlast, JammerLoop, ShieldLoop, FieldDeploy, FieldActivate, TurretDeploy, GrenadeThrow, SearchTone, LockedTone, LockWarning, HomeWarning, FixedSounds };
enum { PlayerImages=56, MaxStateSounds = 11*32 };

typedef struct {
    unsigned visible, next[2], key, icons[2];
    float period, width, offset, colors[2][2][4];
    char names[2][32];
} BeaconStyle;
@interface PlayerOverlay : NSView {
    RoomMixer *room;
    NSImage *images[PlayerImages], *deploymentMarker;
    AVAudioPlayer *messageSound, *buttonPlayer;
    NSMutableArray<AVAudioPlayer *> *ctfVoices;
    NSBitmapImageRep *objectiveBitmap, *scoreBitmap, *clockBitmap, *clusterBitmap, *aimBitmap, *chatBitmap;
    NSMutableArray<GameVoice *> *ambience, *emitters;
    GameVoice *ambientLoop, *hum[8];
    GameVoice *sounds[FixedSounds], *targetSounds[TargetReports];
    GameVoice *remoteShots[12], *remoteFeet[14];
    GameVoice *voices[MaxStateSounds+1], *spinDown;
    unsigned voiceEvents[MaxStateSounds+1];
    PlayerFrame status;
    BOOL replayHUD; float beaconTime;
    simd_float4 lens, cameraRight, cameraUp, cameraForward;
    CounterFont counter;
    NSImage *digits[3][10];
    double nextStep;
    int foot;
}
@property(nonatomic) BOOL practiceHints;
@property(nonatomic) BeaconStyle beaconStyle;
- (void)loadCounter:(const CounterFont *)font atlas:(NSData *)data;
- (void)loadAssets:(const Asset *)assets count:(size_t)count ambience:(size_t)loops sources:(size_t)sources generators:(size_t)generators effect:(float)effect indoors:(BOOL)indoors;
- (BOOL)environment:(const PlayerFrame *)s active:(BOOL)alive;
- (void)movementAudio:(const PlayerFrame *)s skiing:(BOOL)ski time:(double)now;
- (void)updateReplayHUD:(const PlayerFrame *)state;
- (void)update:(PlayerFrame)state skiing:(BOOL)ski;
- (void)projectObjectives:(const Frame *)frame;
- (void)projectiles:(const float *)volume pan:(const float *)direction trigger:(BOOL)trigger;
- (void)ctfAudio:(const unsigned char *)bytes length:(size_t)length gain:(float)gain pan:(float)pan;
- (void)messageAudio:(const PlayerFrame *)state;
- (void)fieldSound:(unsigned)slot gain:(float)gain pan:(float)pan;
- (void)replayShot:(unsigned)slot;
- (void)repairAudio:(BOOL)activate usingTool:(BOOL)active;
- (void)turretShot:(unsigned)slot gain:(float)gain pan:(float)pan;
- (void)generatorBlast:(float)gain pan:(float)pan;
- (void)remoteShot:(unsigned)slot gain:(float)gain pan:(float)pan;
- (void)remoteStep:(unsigned)event gain:(float)gain pan:(float)pan;
- (void)silence;
@end

@implementation PlayerOverlay
- (NSView *)hitTest:(NSPoint)point { return nil; }
- (void)loadAssets:(const Asset *)assets count:(size_t)count ambience:(size_t)loops sources:(size_t)sources generators:(size_t)generators effect:(float)effect indoors:(BOOL)indoors {
    if (generators>8 || count<PlayerImages+FixedSounds || count>PlayerImages+FixedSounds+MaxStateSounds) return;
    room=(indoors || effect>0) ? [[RoomMixer alloc] initWithLevel:effect] : nil;
    spinDown=nil;
    ambience=[NSMutableArray arrayWithCapacity:loops];
    emitters=[NSMutableArray arrayWithCapacity:sources];
    for (size_t i=0;i<count+loops+sources;i++) {
        NSData *data = [NSData dataWithBytes:assets[i].bytes length:assets[i].len];
        if (i<PlayerImages) {
            images[i] = [[NSImage alloc] initWithData:data];
            continue;
        }
        // Local 2D feedback bypasses room reflections and underwater filtering.
        BOOL tone=i>=PlayerImages+SearchTone && i<=PlayerImages+HomeWarning;
        GameVoice *player = [[GameVoice alloc] initWithData:data engine:tone ? nil : room.engine bus:room.bus];
        int sound=(int)i-PlayerImages;
        if (!player) {
            NSLog(@"Player audio %d unavailable",sound);
            if (room) { [self loadAssets:assets count:count ambience:loops sources:sources generators:generators effect:0 indoors:NO]; return; }
            if (i>=count) break; // Keep subsequent ambient slots from shifting.
            continue;
        }
        if (i>=count+loops) {
            [emitters addObject:player];
        } else if (i>=count) {
            player.numberOfLoops=-1;
            [ambience addObject:player];
        } else if (sound<FixedSounds) {
            if (sound>=FootStart && sound<SplashStart)
                remoteFeet[sound-FootStart]=[[GameVoice alloc] initWithData:data engine:room.engine bus:room.bus];
            player.volume = ((sound>=JetLoop && sound<=SkiLoop) || (sound>=FootStart && sound<SplashStart)) ? 0.24 : 0.55;
            if (sound==JammerLoop || sound==CloakLoop || sound==ShieldLoop || sound==RepairUse || sound==JetLoop || sound==SkiLoop || sound==BreathLoop || (sound>=FlightStart && sound<ImpactStart)) player.numberOfLoops=-1;
            if (tone) {
                player.volume=0.24f*assets[i].volume;
                player.numberOfLoops=assets[i].looping ? -1 : 0;
            }
            if (sound==GeneratorHum) {
                for (size_t j=0;j<generators;j++) {
                    hum[j]=j==0 ? player : [[GameVoice alloc] initWithData:data engine:room.engine bus:room.bus];
                    hum[j].numberOfLoops=-1;
                }
            } else sounds[sound]=player;
        } else {
            // Slot zero is silent. Each image state owns its voice, even for shared WAVs.
            unsigned slot=sound-FixedSounds+1;
            voices[slot]=player;
            voiceEvents[slot]=assets[i].event;
            if (assets[i].looping) player.numberOfLoops=-1;
            player.volume=assets[i].volume*(assets[i].looping && !assets[i].event ? 0.24 : 0.55);
            if (assets[i].event==256 && !spinDown) spinDown=player;
            if (assets[i].event==1 && assets[i].weapon<11) {
                // Remote shots remain independent one-shots with distance gain.
                unsigned weapon=assets[i].weapon;
                unsigned model=weapon+(weapon>=4);
                remoteShots[model]=[[GameVoice alloc] initWithData:data engine:room.engine bus:room.bus];
                if (weapon<TargetReports) targetSounds[weapon]=remoteShots[model];
            }
        }
    }
    NSError *error=nil;
    if (room && ![room.engine startAndReturnError:&error]) {
        NSLog(@"Room playback unavailable: %@",error);
        [self loadAssets:assets count:count ambience:loops sources:sources generators:generators effect:0 indoors:NO];
    }
}
- (void)remoteStep:(unsigned)event gain:(float)gain pan:(float)pan {
    if (!event || event>14) return;
    GameVoice *voice=remoteFeet[event-1];
    voice.volume=gain;
    voice.pan=pan;
    [voice play];
}
- (void)remoteShot:(unsigned)slot gain:(float)gain pan:(float)pan {
    if (slot>=12 || gain<=0) return;
    GameVoice *voice=remoteShots[slot];
    voice.volume=gain;
    voice.pan=pan;
    [voice play];
}
- (void)projectiles:(const float *)volume pan:(const float *)direction trigger:(BOOL)trigger {
    for (int i=FlightStart;i<GeneratorBlast;i++) {
        float gain=volume[i-FlightStart];
        BOOL loop=i<ImpactStart;
        if (!loop && !trigger) gain=0;
        if (gain>0 || (!loop && sounds[i].playing))
            sounds[i].pan=direction[i-FlightStart];
        if (gain>0) {
            sounds[i].volume=gain*(loop ? 0.46f : 0.55f);
            if (!loop || !sounds[i].playing) [self play:i];
        } else if (loop && sounds[i].playing) {
            [sounds[i] stop];
        }
    }
}
- (void)generatorBlast:(float)gain pan:(float)pan {
    if (gain>0 || sounds[GeneratorBlast].playing)
        sounds[GeneratorBlast].pan=pan;
    if (gain>0) {
        sounds[GeneratorBlast].volume=gain*0.55f;
        [self play:GeneratorBlast];
    }
}
- (void)fieldSound:(unsigned)slot gain:(float)gain pan:(float)pan {
    sounds[slot].volume=0.55f*gain;
    sounds[slot].pan=pan;
    [self play:slot];
}
- (void)ctfAudio:(const unsigned char *)bytes length:(size_t)length gain:(float)gain pan:(float)pan {
    NSData *clip=[NSData dataWithBytes:bytes length:length];
    if (!ctfVoices) ctfVoices=[NSMutableArray array];
    for (AVAudioPlayer *voice in [ctfVoices copy])
        if (!voice.playing) [ctfVoices removeObject:voice];
    AVAudioPlayer *ctfVoice=[[AVAudioPlayer alloc] initWithData:clip error:NULL];
    ctfVoice.volume=0.55f*gain;
    ctfVoice.pan=pan;
    if ([ctfVoice play]) [ctfVoices addObject:ctfVoice];
}
- (void)messageAudio:(const PlayerFrame *)s {
    if (s->hudSound && s->hudSoundLen) {
        NSData *clip=[NSData dataWithBytes:s->hudSound length:s->hudSoundLen];
        messageSound=[[AVAudioPlayer alloc] initWithData:clip error:NULL];
        messageSound.volume=0.55;
        [messageSound play];
    }
}
- (void)turretShot:(unsigned)slot gain:(float)gain pan:(float)pan {
    if (!slot || slot>MaxStateSounds) return;
    voices[slot].volume=0.55f*gain;
    voices[slot].pan=pan;
    [self replayShot:slot];
}
- (void)repairAudio:(BOOL)activate usingTool:(BOOL)active {
    if (activate) [self play:RepairOn];
    if (active) {
        if (!sounds[RepairUse].playing) [self play:RepairUse];
    } else if (sounds[RepairUse].playing) [sounds[RepairUse] stop];
}
- (void)replayShot:(unsigned)slot {
    if (slot && slot<=MaxStateSounds && voices[slot].numberOfLoops>=0) [voices[slot] play];
}
- (void)silence {
    nextStep=0;
    foot=0;
    [messageSound stop];
    [buttonPlayer stop];
    for (AVAudioPlayer *voice in ctfVoices) [voice stop];
    [ctfVoices removeAllObjects];
    [room setWater:0 stone:0 hall:0];
    [ambientLoop stop];
    ambientLoop=nil;
    for (GameVoice *source in emitters) [source stop];
    for (int i=0;i<FixedSounds;i++) [sounds[i] stop];
    for (int i=0;i<8;i++) [hum[i] stop];
    for (int i=1;i<=MaxStateSounds;i++) [voices[i] stop];
    for (int i=0;i<12;i++) [remoteShots[i] stop];
    for (int i=0;i<14;i++) [remoteFeet[i] stop];
}
- (void)play:(int)i {
    [sounds[i] play];
}
- (NSBitmapImageRep *)snapshot:(NSBitmapImageRep *)bitmap rect:(const unsigned *)rect pixels:(const unsigned char *)pixels {
    const unsigned w=rect[2], h=rect[3];
    if (pixels && w && w<=4096 && h && h<=256) {
        if (!bitmap || bitmap.pixelsWide!=w || bitmap.pixelsHigh!=h)
            bitmap=[[NSBitmapImageRep alloc] initWithBitmapDataPlanes:NULL pixelsWide:w pixelsHigh:h
                bitsPerSample:8 samplesPerPixel:4 hasAlpha:YES isPlanar:NO colorSpaceName:NSDeviceRGBColorSpace
                bytesPerRow:4*w bitsPerPixel:32];
        if (bitmap && memcmp(bitmap.bitmapData,pixels,4*w*h)) {
            memcpy(bitmap.bitmapData,pixels,4*w*h);
            self.needsDisplay=YES;
        }
    } else {
        if (bitmap) self.needsDisplay=YES;
        bitmap=nil;
    }
    return bitmap;
}
- (BOOL)environment:(const PlayerFrame *)s active:(BOOL)alive {
    // A change of output device can stop the engine and unschedule loops.
    if (room && !room.engine.running) {
        [self silence];
        if (![room.engine startAndReturnError:NULL]) return NO;
    }
    [room setWater:s->immersion stone:s->rooms[0] hall:s->rooms[1]];
    // Each mission source owns its timing and position, even for shared WAVs.
    for (NSUInteger i=0;s->emitters && i<emitters.count;i++) {
        EmitterFrame f=s->emitters[i];
        GameVoice *source=emitters[i];
        if (!alive) {
            if (source.playing) [source stop];
            continue;
        }
        if (f.looping && !f.start && f.volume==0 && source.playing) [source stop];
        source.volume=0.24f*f.volume;
        source.pan=f.pan;
        if (f.start && (f.looping ? !source.playing : f.volume>0)) {
            source.numberOfLoops=f.looping ? -1 : 0;
            [source play];
        }
    }
    // Interior AudioLooping2D profiles stay centered as the listener turns.
    GameVoice *loop=alive && s->ambientGain>0 && s->ambientSlot && s->ambientSlot<=ambience.count
        ? ambience[s->ambientSlot-1] : nil;
    if (loop!=ambientLoop) {
        [ambientLoop stop];
        ambientLoop=loop;
    }
    if (ambientLoop) {
        ambientLoop.volume=0.24f*s->ambientGain;
        if (!ambientLoop.playing) [ambientLoop play];
    }
    for (int i=0;i<8;i++) {
        float gain=s->generatorHum[i][0];
        if (alive && gain>0) {
            hum[i].volume=0.24f*gain;
            hum[i].pan=s->generatorHum[i][1];
            if (!hum[i].playing) [hum[i] play];
        } else if (hum[i].playing) [hum[i] stop];
    }
    return YES;
}
- (void)movementAudio:(const PlayerFrame *)s skiing:(BOOL)ski time:(double)now {
    BOOL alive=s->health>0;
    GameVoice *breath=sounds[BreathLoop];
    if (alive && s->breath>0) {
        breath.volume=0.24f*s->breath;
        if (!breath.playing) [self play:BreathLoop];
    } else if (breath.playing) {
        [breath stop];
    }
    BOOL sliding = ski && s->grounded && s->speed>3;
    for (int i=JetLoop;i<=SkiLoop;i++) {
        BOOL active = alive && (i==JetLoop ? s->jetting : sliding);
        if (active && !sounds[i].playing) [sounds[i] play];
        if (!active && sounds[i].playing) [sounds[i] stop];
    }
    if (alive && !sliding && s->grounded && s->speed>1 && now>=nextStep) {
        [self play:FootStart+2*s->stepPair+foot];
        foot ^= 1;
        nextStep = now + fmax(0.19, fmin(0.5, 3.2/s->speed));
    }
}
- (void)update:(PlayerFrame)s skiing:(BOOL)ski {
    // Snapshot the Rust-owned pixels before another simulation update.
    chatBitmap=[self snapshot:chatBitmap rect:s.chatRect pixels:s.chatPixels];
    s.chatPixels=NULL;
    aimBitmap=[self snapshot:aimBitmap rect:s.aimRect pixels:s.aimPixels];
    s.aimPixels=NULL;
    clusterBitmap=[self snapshot:clusterBitmap rect:s.clusterRect pixels:s.clusterPixels];
    s.clusterPixels=NULL;
    objectiveBitmap=[self snapshot:objectiveBitmap rect:s.objectiveRect pixels:s.objectivePixels];
    clockBitmap=[self snapshot:clockBitmap rect:s.clockRect pixels:s.clockPixels];
    s.clockPixels=NULL;
    s.objectivePixels=NULL;
    if (s.scorePixels) {
        const unsigned width=640, height=480;
        if (!scoreBitmap)
            scoreBitmap=[[NSBitmapImageRep alloc] initWithBitmapDataPlanes:NULL pixelsWide:width pixelsHigh:height
                bitsPerSample:8 samplesPerPixel:4 hasAlpha:YES isPlanar:NO colorSpaceName:NSDeviceRGBColorSpace
                bytesPerRow:4*width bitsPerPixel:32];
        if (scoreBitmap && memcmp(scoreBitmap.bitmapData,s.scorePixels,4*width*height)) {
            memcpy(scoreBitmap.bitmapData,s.scorePixels,4*width*height);
            self.needsDisplay=YES;
        }
    } else if (scoreBitmap) {
        scoreBitmap=nil;
        self.needsDisplay=YES;
    }
    s.scorePixels=NULL;
    BOOL alive = s.health>0;
    if (![self environment:&s active:alive]) return;
    for (int i=0;i<TargetReports;i++) {
        if (!s.returnFire && status.returnFire) [targetSounds[i] stop];
        if (s.shotVolume[i]>0 || targetSounds[i].playing)
            targetSounds[i].pan=s.reportPan[i];
        if (s.shotVolume[i]>0) {
            targetSounds[i].volume = s.shotVolume[i];
            [targetSounds[i] play];
        }
    }
    unsigned slot=alive && s.stateSound<=MaxStateSounds ? s.stateSound : 0;
    GameVoice *voice=voices[slot];
    GameVoice *previous=voices[status.stateSound];
    if (slot!=status.stateSound && (previous.numberOfLoops<0 || (voiceEvents[status.stateSound] & (128|256))))
        [previous stop];
    if (s.events & 128) [spinDown stop];
    // Switching during spin-up leaves the old state before its wind-down can play.
    if ((s.events & 256) && s.weapon!=status.weapon) {
        [spinDown play];
    }
    if (voice && (voice.numberOfLoops<0 ? !voice.playing :
            slot!=status.stateSound || (s.events & voiceEvents[slot]))) {
        [voice play];
    }
    s.stateSound=slot;
    if (s.throwGain>0) {
        sounds[GrenadeThrow].volume=0.55f*s.throwGain;
        sounds[GrenadeThrow].pan=s.throwPan;
        [self play:GrenadeThrow];
    }
    if (s.cameraVoice && s.cameraVoice<=MaxStateSounds && s.cameraGain>0) {
        GameVoice *attach=voices[s.cameraVoice];
        attach.volume=0.55f*s.cameraGain;
        attach.pan=s.cameraPan;
        [attach play];
    }
    if (s.flashVoice && s.flashVoice<=MaxStateSounds && s.flashGain>0) {
        GameVoice *flash=voices[s.flashVoice];
        flash.volume=0.55f*s.flashGain;
        flash.pan=s.flashPan;
        [flash play];
    }
    for (unsigned i=0;i<4;i++) {
        unsigned slot=s.vehicleVoices[i];
        if (!slot || slot>MaxStateSounds) continue;
        GameVoice *voice=voices[slot];
        voice.volume=0.55f*s.vehicleMix[i][0];
        voice.pan=s.vehicleMix[i][1];
        [voice play];
    }
    for (unsigned i=0;i<5;i++) {
        unsigned slot=s.flightVoices[i];
        unsigned previous=status.flightVoices[i];
        if (previous && previous<=MaxStateSounds && previous!=slot) [voices[previous] stop];
        if (!slot || slot>MaxStateSounds) continue;
        GameVoice *voice=voices[slot];
        if (s.flightMix[i][0]>0) {
            voice.volume=0.24f*s.flightMix[i][0];
            voice.pan=s.flightMix[i][1];
            if (!voice.playing) [voice play];
        } else if (voice.playing) [voice stop];
    }
    GameVoice *burn=s.flareVoice<=MaxStateSounds ? voices[s.flareVoice] : nil;
    if (burn && s.burnGain>0) {
        burn.volume=0.24f*s.burnGain;
        burn.pan=s.burnPan;
        if (!burn.playing) [burn play];
    } else if (burn.playing) [burn stop];
    if (!alive) s.clientTones=0;
    for (int i=SearchTone;i<=HomeWarning;i++) {
        unsigned bit=1u<<(i-SearchTone);
        GameVoice *tone=sounds[i];
        if (!(s.clientTones & bit)) {
            if (tone.playing) [tone stop];
        } else if (!(status.clientTones & bit) || (tone.numberOfLoops<0 && !tone.playing)) {
            [tone play];
        }
    }
    if (!alive || s.elfSound>MaxStateSounds) s.elfSound=0;
    if (s.elfSound!=status.elfSound) [voices[status.elfSound] stop];
    if (s.elfSound && !voices[s.elfSound].playing) [voices[s.elfSound] play];
    [self repairAudio:alive && s.weapon==4 && status.weapon!=4 usingTool:alive && s.repairTarget];
    if (alive && s.jamming) {
        if (!sounds[JammerLoop].playing) [self play:JammerLoop];
    } else if (sounds[JammerLoop].playing) [sounds[JammerLoop] stop];
    if (alive && s.cloakActive) {
        if (!sounds[CloakLoop].playing) [self play:CloakLoop];
    } else if (sounds[CloakLoop].playing) [sounds[CloakLoop] stop];
    if (alive && s.shieldActive) {
        if (!sounds[ShieldLoop].playing) [self play:ShieldLoop];
    } else if (sounds[ShieldLoop].playing) [sounds[ShieldLoop] stop];
    if (s.sensorCount[0]>status.sensorCount[0]) [self play:MotionDeploy];
    if (s.sensorCount[1]>status.sensorCount[1]) [self play:PulseDeploy];
    if (s.pickedUpPack) [self play:PackPickup];
    if (s.throwSound) [self play:PackThrow];
    if (s.ctfVoice && s.ctfVoiceLen)
        [self ctfAudio:s.ctfVoice length:s.ctfVoiceLen gain:s.ctfMix[0] pan:s.ctfMix[1]];
    if (s.buttonSound && s.buttonSoundLen) {
        NSData *clip=[NSData dataWithBytes:s.buttonSound length:s.buttonSoundLen];
        buttonPlayer=[[AVAudioPlayer alloc] initWithData:clip error:NULL];
        buttonPlayer.volume=s.buttonVolume;
        [buttonPlayer play];
        s.buttonSound=NULL;
    }
    [self messageAudio:&s];
    for(unsigned k=0;k<4;k++) if(s.sentryCount[k]>status.sentryCount[k]) [self play:TurretDeploy];
    if (s.sensorCount[2]>status.sensorCount[2]) [self play:FieldDeploy];
    if (s.stationActivated) [self play:s.stationActivated==2 ? FieldActivate : StationActivate];
    if (s.events & 16) [self play:DeathCry];
    if (s.landing) [self play:LandingStart+s.landing-1];
    if (s.splash) [self play:SplashStart+s.splash-1];
    // Rust has already combined simultaneous sources by the loudest gain.
    if (s.sensorGain>0 || sounds[SensorBlast].playing) sounds[SensorBlast].pan=s.sensorPan;
    if (s.sensorGain>0) {
        sounds[SensorBlast].volume=s.sensorGain*0.55f;
        [self play:SensorBlast];
    }
    [self generatorBlast:s.generatorGain pan:s.generatorPan];
    [self projectiles:s.projectileAudio pan:s.projectilePan trigger:YES];
    [self movementAudio:&s skiing:ski time:CACurrentMediaTime()];
    if (memcmp(s.deployIndicator,status.deployIndicator,sizeof(s.deployIndicator))) {
        deploymentMarker=nil;
        const float *d=s.deployIndicator;
        if (d[3]>0) {
            NSImage *source=images[19];
            NSColor *tint=[NSColor colorWithRed:d[0] green:d[1] blue:d[2] alpha:1];
            deploymentMarker=[NSImage imageWithSize:NSMakeSize(d[4],d[5]) flipped:NO drawingHandler:^BOOL(NSRect bounds) {
                CGContextRef context=NSGraphicsContext.currentContext.CGContext;
                CGContextBeginTransparencyLayer(context,NULL);
                [source drawInRect:bounds];
                [tint setFill];
                NSRectFillUsingOperation(bounds,NSCompositingOperationSourceIn);
                CGContextEndTransparencyLayer(context);
                return YES;
            }];
        }
        self.needsDisplay=YES;
    }
    if (s.beaconCount!=status.beaconCount || memcmp(s.objectives,status.objectives,sizeof(s.objectives)) || s.remote!=status.remote || s.damageFlash!=status.damageFlash || s.whiteout!=status.whiteout || s.charges!=status.charges ||
        memcmp(&s.inventoryPanel,&status.inventoryPanel,sizeof(WeaponPanel)) ||
        memcmp(&s.backpackPanel,&status.backpackPanel,sizeof(BackpackPanel)) ||
        memcmp(&s.weaponPanel,&status.weaponPanel,sizeof(WeaponPanel)) ||
        s.packIcon!=status.packIcon || s.jamming!=status.jamming || s.cloakActive!=status.cloakActive || s.cloaked!=status.cloaked || s.shieldFlash!=status.shieldFlash || s.shieldActive!=status.shieldActive || s.wornPack!=status.wornPack ||
        s.chase.reticleDrop!=status.chase.reticleDrop || s.weapon!=status.weapon || s.ammo!=status.ammo || s.health!=status.health || (int)(s.energy*100)!=(int)(status.energy*100) ||
        (int)(s.cooldown*20)!=(int)(status.cooldown*20) || s.respawn!=status.respawn)
        self.needsDisplay = YES;
    status=s;
}
- (void)loadCounter:(const CounterFont *)font atlas:(NSData *)data {
    NSBitmapImageRep *atlas=[[NSBitmapImageRep alloc] initWithData:data];
    if (!atlas || atlas.bitsPerSample!=8 || atlas.samplesPerPixel!=1) return;
    counter=*font;
    for (int n=0;n<10;n++) {
        const unsigned char *g=counter.digits[n];
        if (g[0]+g[2]>atlas.pixelsWide || g[1]+g[3]>atlas.pixelsHigh) continue;
        for (int mode=0;mode<3;mode++) {
            NSBitmapImageRep *rep=[[NSBitmapImageRep alloc] initWithBitmapDataPlanes:NULL
                pixelsWide:g[2] pixelsHigh:g[3] bitsPerSample:8 samplesPerPixel:4 hasAlpha:YES
                isPlanar:NO colorSpaceName:NSDeviceRGBColorSpace bytesPerRow:0 bitsPerPixel:0];
            for (int y=0;y<g[3];y++) for (int x=0;x<g[2];x++) {
                NSUInteger coverage=0;
                [atlas getPixel:&coverage atX:g[0]+x y:g[1]+y];
                unsigned char *pixel=rep.bitmapData+y*rep.bytesPerRow+x*4;
                for (int c=0;c<3;c++) pixel[c]=(counter.colors[mode][c]*coverage+127)/255;
                pixel[3]=coverage;
            }
            digits[mode][n]=[[NSImage alloc] initWithSize:NSMakeSize(g[2],g[3])];
            [digits[mode][n] addRepresentation:rep];
        }
    }
}
- (void)drawCount:(unsigned)value mode:(int)mode x:(CGFloat)x top:(CGFloat)y width:(CGFloat)width opacity:(CGFloat)opacity {
    char amount[12];
    snprintf(amount,sizeof amount,"%u",value);
    // Treat the profile's opaque fill as the counter backing. Centre
    // the digits between the two horizontal insets of the panel.
    CGFloat advance=0;
    for (const char *s=amount;*s;s++) advance+=counter.digits[*s-'0'][6];
    if (mode!=2 && counter.fill[3]) {
        [[NSColor colorWithDeviceRed:counter.fill[0]/255. green:counter.fill[1]/255.
            blue:counter.fill[2]/255. alpha:opacity] setFill];
        NSRectFill(NSMakeRect(x,y-counter.height,width,counter.height));
    }
    x+=floor((width-advance)/2);
    CGFloat baseline=y-counter.baseline;
    for (const char *s=amount;*s;s++) {
        int n=*s-'0';
        const unsigned char *g=counter.digits[n];
        NSRect dst=NSMakeRect(x+(int8_t)g[4],baseline+(int8_t)g[5]-g[3],g[2],g[3]);
        [digits[mode][n] drawInRect:dst fromRect:NSZeroRect
            operation:NSCompositingOperationSourceOver fraction:opacity];
        x+=g[6];
    }
}
- (void)drawBackpack {
    const BackpackPanel *p=&status.backpackPanel;
    if (!p->extent[0] || !status.packIcon || status.packIcon>=PlayerImages || p->background>=PlayerImages) return;
    CGFloat left=NSWidth(self.bounds)-p->margin[0]-p->extent[0], top=p->margin[1]+p->extent[1];
    [images[p->background] drawInRect:NSMakeRect(left,p->margin[1],p->extent[0],p->extent[1])];
    [images[status.packIcon] drawInRect:NSMakeRect(left+p->icon[0],top-p->icon[1]-p->iconSize[1],
        p->iconSize[0],p->iconSize[1])];
    if (p->count)
        [self drawCount:p->count mode:2 x:left+p->text[0] top:top-p->text[1] width:p->textSize[0] opacity:1];
}
- (void)drawPanel:(const WeaponPanel *)panel horizontal:(BOOL)horizontal {
    if (!panel->count || !panel->opacity) return;
    for (int i=0;i<3;i++) if (panel->textures[i]>=PlayerImages) return;
    // Torque offsets start at the top left. AppKit's origin is at the bottom left.
    CGFloat left=NSWidth(self.bounds)-panel->margin[0]-panel->extent[0];
    CGFloat top=panel->margin[1]+panel->extent[1];
    NSImage *background=images[panel->textures[0]];
    [NSGraphicsContext saveGraphicsState];
    NSGraphicsContext.currentContext.imageInterpolation=NSImageInterpolationNone;
    NSRectClip(NSMakeRect(left,panel->margin[1],panel->extent[0],panel->extent[1]));
    for (unsigned i=0;i<panel->count && i<11;i++) {
        void (^draw)(unsigned,const float *)=^(unsigned index,const float *offset){
            if (index>=PlayerImages) return;
            NSImage *image=images[index];
            NSRect dst=NSMakeRect(left+offset[0],top-offset[1]-image.size.height,image.size.width,image.size.height);
            [image drawInRect:dst fromRect:NSZeroRect operation:NSCompositingOperationSourceOver fraction:panel->opacity];
        };
        draw(panel->textures[0],panel->background);
        if (panel->rows[i].active) draw(panel->textures[1],panel->highlight);
        draw(panel->rows[i].icon,panel->icon);
        if (panel->rows[i].ammo<0) draw(panel->textures[2],panel->ammo);
        else {
            [self drawCount:panel->rows[i].ammo mode:panel->rows[i].active!=0
                x:left+panel->ammo[0] top:top-panel->ammo[1]
                width:background.size.width-2*panel->ammo[0] opacity:panel->opacity];
        }
        if (horizontal) left+=background.size.width+panel->spacing;
        else top-=background.size.height+panel->spacing;
    }
    [NSGraphicsContext restoreGraphicsState];
}
- (void)projectObjectives:(const Frame *)frame {
    if (status.beaconCount && self.beaconStyle.visible) {
        beaconTime=frame->options.x;
        self.needsDisplay=YES;
    }
    if (simd_all(lens==frame->eyeAspect) && simd_all(cameraRight==frame->right) &&
        simd_all(cameraUp==frame->up) && simd_all(cameraForward==frame->forward)) return;
    lens=frame->eyeAspect;
    cameraRight=frame->right;
    cameraUp=frame->up;
    cameraForward=frame->forward;
    for (int i=0;i<4;i++) if (status.objectives[i].image) { self.needsDisplay=YES; break; }
}

- (void)drawBeacons {
    if (!self.beaconStyle.visible || !status.beaconCount || lens.w<=0) return;
    CGFloat midX=NSMidX(self.bounds), midY=NSMidY(self.bounds);
    BeaconStyle style=self.beaconStyle;
    if (style.period<=0) return;
    // A cluster of placements gets one readout, selected by the reticle.
    CGFloat closest=64;
    NSPoint anchor=NSZeroPoint;
    NSString *label=nil;
    NSColor *tint=nil;
    for (unsigned i=0;i<status.beaconCount;i++) {
        unsigned mode=status.beaconHud[i];
        if (!mode || mode>2) continue;
        const float *p=status.beacons[i];
        simd_float3 d=(simd_float3){p[0],p[1],p[2]}-lens.xyz;
        float depth=simd_dot(d,cameraForward.xyz);
        if (depth<=cameraRight.w) continue;
        float scale=midY*cameraForward.w/depth;
        CGFloat x=round(midX+simd_dot(d,cameraRight.xyz)*scale);
        CGFloat y=round(midY+simd_dot(d,cameraUp.xyz)*scale);
        if (x < -16 || x>2*midX+16 || y < -64 || y>2*midY+16) continue;
        const float *from=style.colors[mode-1][0], *to=style.colors[mode-1][1];
        NSColor *start=[NSColor colorWithSRGBRed:from[0] green:from[1] blue:from[2] alpha:from[3]];
        NSColor *end=[NSColor colorWithSRGBRed:to[0] green:to[1] blue:to[2] alpha:to[3]];
        CGFloat height=fmin(48,fmax(16,scale));
        NSGradient *line=[[NSGradient alloc] initWithStartingColor:start endingColor:end];
        [line drawInRect:NSMakeRect(x-style.width/2,y,style.width,height) angle:90];
        [NSGraphicsContext saveGraphicsState];
        CGContextRef ctx=NSGraphicsContext.currentContext.CGContext;
        CGContextTranslateCTM(ctx,x,y);
        CGContextBeginTransparencyLayer(ctx,NULL);
        [images[style.icons[0]] drawInRect:NSMakeRect(-12,-12,24,24)];
        if (mode==1) {
            CGContextTranslateCTM(ctx,0,height);
            CGContextRotateCTM(ctx,beaconTime*2*M_PI/style.period);
            [images[style.icons[1]] drawInRect:NSMakeRect(-16,-16,32,32)];
        }
        [end setFill];
        NSRectFillUsingOperation(NSMakeRect(-96,-96,192,192),NSCompositingOperationSourceIn);
        CGContextEndTransparencyLayer(ctx);
        [NSGraphicsContext restoreGraphicsState];
        CGFloat gap=hypot(x-midX,y-midY);
        if (gap>=closest) continue;
        closest=gap;
        label=[NSString stringWithFormat:@"%s %.0fm",style.names[mode-1],simd_length(d)];
        anchor=NSMakePoint(x,y+height+style.offset);
        tint=[end colorWithAlphaComponent:1];
    }
    if (!label) return;
    NSDictionary *attrs=@{NSFontAttributeName:[NSFont monospacedDigitSystemFontOfSize:11 weight:NSFontWeightSemibold],
        NSForegroundColorAttributeName:tint,NSStrokeColorAttributeName:NSColor.blackColor,NSStrokeWidthAttributeName:@(-3)};
    anchor.x=round(anchor.x-[label sizeWithAttributes:attrs].width/2);
    [label drawAtPoint:anchor withAttributes:attrs];
}
- (void)drawObjectives {
    if (lens.w<=0) return;
    for (int i=0;i<4;i++) {
        const Objective *m=&status.objectives[i];
        if (!m->image || m->image>=PlayerImages) continue;
        simd_float3 d=(simd_float3){m->position[0],m->position[1],m->position[2]}-lens.xyz;
        float z=simd_dot(d,cameraForward.xyz);
        if (z<=cameraRight.w) continue;
        float x=simd_dot(d,cameraRight.xyz)*cameraForward.w/(z*lens.w);
        float y=simd_dot(d,cameraUp.xyz)*cameraForward.w/z;
        if (fabsf(x)>1 || fabsf(y)>1) continue;
        CGFloat cx=round(NSWidth(self.bounds)*(1+x)/2);
        CGFloat cy=round(NSHeight(self.bounds)*(1+y)/2);
        NSImage *image=images[m->image];
        NSSize size=image.size;
        NSRect icon=NSMakeRect(cx-size.width/2,cy-size.height/2,size.width,size.height);
        const unsigned char *c=m->color;
        NSColor *color=[NSColor colorWithSRGBRed:c[0]/255. green:c[1]/255. blue:c[2]/255. alpha:c[3]/255.];
        CGContextRef context=NSGraphicsContext.currentContext.CGContext;
        CGContextBeginTransparencyLayer(context,NULL);
        [image drawInRect:icon];
        if (m->modulated) {
            [color setFill];
            NSRectFillUsingOperation(icon,NSCompositingOperationSourceIn);
        }
        CGContextEndTransparencyLayer(context);
        NSString *label=[NSString stringWithUTF8String:m->name] ?: @"";
        if (m->distance) label=[label stringByAppendingFormat:@" %.0fm",simd_length(d)];
        NSDictionary *style=@{NSFontAttributeName:[NSFont monospacedDigitSystemFontOfSize:11 weight:NSFontWeightSemibold],
                              NSForegroundColorAttributeName:color, NSStrokeColorAttributeName:NSColor.blackColor,
                              NSStrokeWidthAttributeName:@(-3)};
        [label drawAtPoint:NSMakePoint(round(cx-[label sizeWithAttributes:style].width/2),NSMaxY(icon)) withAttributes:style];
    }
}
- (void)updateReplayHUD:(const PlayerFrame *)state {
    replayHUD=YES;
    if (status.beaconCount!=state->beaconCount) self.needsDisplay=YES;
    status.beaconCount=state->beaconCount;
    memcpy(status.beacons,state->beacons,state->beaconCount*sizeof(state->beacons[0]));
    memcpy(status.beaconHud,state->beaconHud,state->beaconCount*sizeof(state->beaconHud[0]));
    memcpy(status.chatRect,state->chatRect,sizeof(status.chatRect));
    chatBitmap=[self snapshot:chatBitmap rect:state->chatRect pixels:state->chatPixels];
    memcpy(status.aimRect,state->aimRect,sizeof(status.aimRect));
    aimBitmap=[self snapshot:aimBitmap rect:state->aimRect pixels:state->aimPixels];
    memcpy(status.objectiveRect,state->objectiveRect,sizeof(status.objectiveRect));
    objectiveBitmap=[self snapshot:objectiveBitmap rect:state->objectiveRect pixels:state->objectivePixels];
    self.hidden=!chatBitmap && !aimBitmap && !objectiveBitmap && !status.beaconCount;
}
- (void)drawAimAtX:(CGFloat)cx y:(CGFloat)cy {
    if (aimBitmap) {
        CGFloat w=status.aimRect[2], h=status.aimRect[3];
        // Transparent reticle pixels must preserve world markers underneath.
        [aimBitmap drawInRect:NSMakeRect(cx-w/2,cy-h/2,w,h) fromRect:NSZeroRect
            operation:NSCompositingOperationSourceOver fraction:1 respectFlipped:NO hints:nil];
    }
}
- (void)drawTeamScores {
    if (objectiveBitmap) {
        const unsigned *r=status.objectiveRect;
        [objectiveBitmap drawInRect:NSMakeRect(r[0],r[1],r[2],r[3])];
    }
}
- (void)drawChat {
    if (chatBitmap) {
        const unsigned *r=status.chatRect;
        [chatBitmap drawInRect:NSMakeRect(r[0],NSHeight(self.bounds)-r[1]-r[3],r[2],r[3])
            fromRect:NSZeroRect operation:NSCompositingOperationSourceOver fraction:1 respectFlipped:NO hints:nil];
    }
}
- (void)drawRect:(NSRect)rect {
    if (replayHUD || !status.continueButton[2]) [self drawBeacons];
    if (replayHUD) {
        [self drawTeamScores];
        [self drawChat];
        [self drawAimAtX:NSMidX(self.bounds) y:NSMidY(self.bounds)];
        return;
    }
    if (!status.remote && !status.continueButton[2]) [self drawPlayerHUD];
    if (scoreBitmap) {
        CGFloat scale=fmin(1,fmin(NSWidth(self.bounds)/640,NSHeight(self.bounds)/480));
        NSRect canvas=NSMakeRect(NSMidX(self.bounds)-320*scale,NSMidY(self.bounds)-240*scale,640*scale,480*scale);
        [scoreBitmap drawInRect:canvas];
        if (status.continueButton[2] && chatBitmap) {
            const unsigned *r=status.chatRect;
            [chatBitmap drawInRect:NSMakeRect(NSMinX(canvas)+scale*r[0],NSMaxY(canvas)-scale*(r[1]+r[3]),scale*r[2],scale*r[3])];
        }
    }
    if (status.whiteout>0 && status.health>0) {
        [[NSColor colorWithWhite:1 alpha:status.whiteout] setFill];
        NSRectFillUsingOperation(rect,NSCompositingOperationSourceOver);
    }
    if (status.damageFlash>0 && status.health>0) {
        [[NSColor colorWithSRGBRed:1 green:0 blue:0 alpha:status.damageFlash] setFill];
        NSRectFillUsingOperation(rect,NSCompositingOperationSourceOver);
    }
}
- (void)drawPlayerHUD {
    CGFloat cx=NSMidX(self.bounds), cy=NSMidY(self.bounds);
    NSDictionary *style=@{NSFontAttributeName:[NSFont monospacedDigitSystemFontOfSize:16 weight:NSFontWeightBold],
                          NSForegroundColorAttributeName:NSColor.whiteColor};
    [self drawChat];
    if (self.practiceHints && status.health<=0 && !status.chase.pose.count) {
        [[NSColor colorWithRed:0.18 green:0.01 blue:0.01 alpha:0.55] setFill];
        NSRectFill(self.bounds);
        NSString *msg=status.respawn>0 ?
            [NSString stringWithFormat:@"Respawn available in %.1f",ceil(status.respawn*10.)/10.] :
            @"Fire, jump or jet to respawn";
        [msg drawAtPoint:NSMakePoint(cx-[msg sizeWithAttributes:style].width/2,cy) withAttributes:style];
        return;
    }
    [self drawObjectives];
    if (status.shieldFlash>0) {
        NSColor *edge=[NSColor colorWithRed:0.2 green:0.8 blue:1 alpha:0.38*status.shieldFlash];
        NSGradient *pulse=[[NSGradient alloc] initWithStartingColor:[edge colorWithAlphaComponent:0] endingColor:edge];
        [pulse drawInRect:self.bounds relativeCenterPosition:NSZeroPoint];
    }
    // GuiProgressCtrl uses centered horizontal and relative vertical sizing.
    const float *g=status.flagGauge;
    if (g[0]>0 && g[4]>=0) {
        CGFloat height=NSHeight(self.bounds);
        NSRect bar=NSMakeRect(round(cx-g[0]*0.5),round(height*(1-g[1]-g[2])),g[0],round(height*g[2]));
        // The base install leaves the two user preference colours unset.
        [[NSColor colorWithRed:0.18 green:0.78 blue:0.86 alpha:0.85] setFill];
        NSRectFillUsingOperation(NSMakeRect(bar.origin.x,bar.origin.y,bar.size.width*g[4],bar.size.height),NSCompositingOperationSourceOver);
        if (g[3]) {
            [NSColor.whiteColor setStroke];
            [NSBezierPath strokeRect:NSInsetRect(bar,0.5,0.5)];
        }
    }
    [self drawTeamScores];
    [self drawBackpack];
    [self drawPanel:&status.inventoryPanel horizontal:YES];
    if (self.practiceHints && status.wornPack==CloakingPack && status.cloakActive && !status.cloaked)
        [@"REVEALED" drawAtPoint:NSMakePoint(93,104) withAttributes:style];
    // Same vertical projection as projectWorld in the terrain shader.
    cy -= status.chase.reticleDrop * chaseScale * cy;
    [self drawAimAtX:cx y:cy];
    if (deploymentMarker) {
        NSSize extent=deploymentMarker.size;
        [deploymentMarker drawInRect:NSMakeRect(cx-extent.width/2,cy-extent.height/2,extent.width,extent.height)
            fromRect:NSZeroRect operation:NSCompositingOperationSourceOver fraction:status.deployIndicator[3]];
    }
    if (clusterBitmap) {
        const unsigned *r=status.clusterRect;
        [clusterBitmap drawInRect:NSMakeRect(NSWidth(self.bounds)-r[0]-r[2],NSHeight(self.bounds)-r[1]-r[3],r[2],r[3])];
    }
    if (clockBitmap) {
        const unsigned *r=status.clockRect;
        // NSBitmapImageRep's short draw copies transparent pixels over the sensor.
        [clockBitmap drawInRect:NSMakeRect(NSWidth(self.bounds)-r[0]-r[2],NSHeight(self.bounds)-r[1]-r[3],r[2],r[3])
            fromRect:NSZeroRect operation:NSCompositingOperationSourceOver fraction:1
            respectFlipped:NO hints:nil];
    }
    [self drawPanel:&status.weaponPanel horizontal:NO];
}
@end
