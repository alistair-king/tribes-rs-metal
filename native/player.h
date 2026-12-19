#import <AVFoundation/AVFoundation.h>
#import "room.h"

// Vertical focal length in half-screen heights, shared by Metal and the HUD.
static const float eyeScale = 1.45f, chaseScale = 1.18f;

typedef struct { float volume, pan; unsigned looping, start; } EmitterFrame;
typedef struct { const unsigned char *bytes; size_t len; float volume; unsigned looping, event, weapon; } Asset;
typedef struct {
    float eye[3], speed, energy;
    int grounded, jetting;
    float pitch, health, cooldown, respawn;
    unsigned ammo, events;
    unsigned weapon;
    float cycle, flashStrength, effects[40][8];
    const float *fragments;
    size_t fragmentCount;
    const float *casingInstances;
    size_t casingCount;
    float tracers[32][8];
    float targets[12][12];
    unsigned targetCount, placed, lastClass;
    float lastDamage, lastHealth;
    unsigned targetMode, returnFire, motionSensors;
    float shotVolume[3], travel[12];
    struct { float bones[36][8]; unsigned count; } poses[12];
    float muzzles[12][8];
    const float *smoke[20+5*4];
    size_t smokeCount[20+5*4];
    float launcherPoses[13][3][8];
    float mortarPhases[2];
    unsigned stateSound;
    float projectileAudio[11], projectilePan[11], reportPan[3], generatorGain, generatorPan, sensorGain, sensorPan;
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
    unsigned wornPack, pickedUpPack, dropKind[16], droppedCount;
    float drops[16][4];
    unsigned deployedNetwork, armourOrder;
    float sensorStatus[3];
    unsigned sensorCount[3], ping, charges, contacts;
    float sensors[3][32][12];
    const char *deployError;
} PlayerFrame;

// PLAYER_PATHS, ground sounds, four flight loops, seven impacts, generator destruction, repair clips, hum, station activation, pack throw, pickup, cloak, sensor deployment and destruction, jammer and shield, then image states.
enum { DeathCry, JetLoop, SkiLoop, LandingStart, FootStart=LandingStart+4,
       SplashStart=FootStart+7*2, BreathLoop=SplashStart+4, FlightStart=BreathLoop+1,
       ImpactStart=FlightStart+4, GeneratorBlast=ImpactStart+7, RepairOn, RepairUse, GeneratorHum, StationActivate, PackThrow, PackPickup, CloakLoop, MotionDeploy, PulseDeploy, SensorBlast, JammerLoop, ShieldLoop, FieldDeploy, FieldActivate, FixedSounds };
enum { PlayerImages=19, MaxStateSounds = 4*32 };

@interface PlayerOverlay : NSView {
    RoomMixer *room;
    NSImage *images[PlayerImages];
    NSMutableArray<GameVoice *> *ambience, *emitters;
    GameVoice *ambientLoop, *hum[8];
    GameVoice *sounds[FixedSounds], *targetSounds[3];
    GameVoice *voices[MaxStateSounds+1], *spinDown;
    unsigned voiceEvents[MaxStateSounds+1];
    PlayerFrame status;
    double nextStep;
    int foot;
}
- (void)loadAssets:(const Asset *)assets count:(size_t)count ambience:(size_t)loops sources:(size_t)sources generators:(size_t)generators effect:(float)effect indoors:(BOOL)indoors;
- (void)update:(PlayerFrame)state skiing:(BOOL)ski;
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
        GameVoice *player = [[GameVoice alloc] initWithData:data engine:room.engine bus:room.bus];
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
            player.volume = ((sound>=JetLoop && sound<=SkiLoop) || (sound>=FootStart && sound<SplashStart)) ? 0.24 : 0.55;
            if (sound==JammerLoop || sound==CloakLoop || sound==ShieldLoop || sound==RepairUse || sound==JetLoop || sound==SkiLoop || sound==BreathLoop || (sound>=FlightStart && sound<ImpactStart)) player.numberOfLoops=-1;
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
            if (assets[i].event==1 && assets[i].weapon<3) {
                // Remote shots remain independent one-shots with distance gain.
                unsigned weapon=assets[i].weapon;
                targetSounds[weapon]=[[GameVoice alloc] initWithData:data engine:room.engine bus:room.bus];
            }
        }
    }
    NSError *error=nil;
    if (room && ![room.engine startAndReturnError:&error]) {
        NSLog(@"Room playback unavailable: %@",error);
        [self loadAssets:assets count:count ambience:loops sources:sources generators:generators effect:0 indoors:NO];
    }
}
- (void)silence {
    [room setWater:0 stone:0 hall:0];
    [ambientLoop stop];
    ambientLoop=nil;
    for (GameVoice *source in emitters) [source stop];
    for (int i=0;i<FixedSounds;i++) [sounds[i] stop];
    for (int i=0;i<8;i++) [hum[i] stop];
    for (int i=1;i<=MaxStateSounds;i++) [voices[i] stop];
    for (int i=0;i<3;i++) [targetSounds[i] stop];
}
- (void)play:(int)i {
    [sounds[i] play];
}
- (void)update:(PlayerFrame)s skiing:(BOOL)ski {
    // A change of output device can stop the engine and unschedule loops.
    if (room && !room.engine.running) {
        [self silence];
        if (![room.engine startAndReturnError:NULL]) return;
    }
    [room setWater:s.immersion stone:s.rooms[0] hall:s.rooms[1]];
    BOOL alive = s.health>0;
    // Each mission source owns its timing and position, even for shared WAVs.
    for (NSUInteger i=0;s.emitters && i<emitters.count;i++) {
        EmitterFrame f=s.emitters[i];
        GameVoice *source=emitters[i];
        if (!alive) {
            if (source.playing) [source stop];
            continue;
        }
        source.volume=0.24f*f.volume;
        source.pan=f.pan;
        if (f.start && (f.looping ? !source.playing : f.volume>0)) {
            source.numberOfLoops=f.looping ? -1 : 0;
            [source play];
        }
    }
    // Interior AudioLooping2D profiles stay centered as the listener turns.
    GameVoice *loop=alive && s.ambientGain>0 && s.ambientSlot && s.ambientSlot<=ambience.count
        ? ambience[s.ambientSlot-1] : nil;
    if (loop!=ambientLoop) {
        [ambientLoop stop];
        ambientLoop=loop;
    }
    if (ambientLoop) {
        ambientLoop.volume=0.24f*s.ambientGain;
        if (!ambientLoop.playing) [ambientLoop play];
    }
    for (int i=0;i<3;i++) {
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
    for (int i=0;i<8;i++) {
        float gain=s.generatorHum[i][0];
        if (alive && gain>0) {
            hum[i].volume=0.24f*gain;
            hum[i].pan=s.generatorHum[i][1];
            if (!hum[i].playing) [hum[i] play];
        } else if (hum[i].playing) [hum[i] stop];
    }
    if (alive && s.weapon==4 && status.weapon!=4) [self play:RepairOn];
    if (alive && s.repairTarget) {
        if (!sounds[RepairUse].playing) [self play:RepairUse];
    } else if (sounds[RepairUse].playing) [sounds[RepairUse] stop];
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
    if (s.droppedCount>status.droppedCount) [self play:PackThrow];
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
    if (s.generatorGain>0 || sounds[GeneratorBlast].playing)
        sounds[GeneratorBlast].pan=s.generatorPan;
    if (s.generatorGain>0) {
        sounds[GeneratorBlast].volume=s.generatorGain*0.55f;
        [self play:GeneratorBlast];
    }
    for (int i=FlightStart;i<GeneratorBlast;i++) {
        float gain=s.projectileAudio[i-FlightStart];
        BOOL loop=i<ImpactStart;
        if (gain>0 || (!loop && sounds[i].playing))
            sounds[i].pan=s.projectilePan[i-FlightStart];
        if (gain>0) {
            sounds[i].volume=gain*(loop ? 0.46f : 0.55f);
            if (!loop || !sounds[i].playing) [self play:i];
        } else if (loop && sounds[i].playing) {
            [sounds[i] stop];
        }
    }
    GameVoice *breath=sounds[BreathLoop];
    if (alive && s.breath>0) {
        breath.volume=0.24f*s.breath;
        if (!breath.playing) [self play:BreathLoop];
    } else if (breath.playing) {
        [breath stop];
    }
    BOOL sliding = ski && s.grounded && s.speed>3;
    for (int i=JetLoop;i<=SkiLoop;i++) {
        BOOL active = alive && (i==JetLoop ? s.jetting : sliding);
        if (active && !sounds[i].playing) [sounds[i] play];
        if (!active && sounds[i].playing) [sounds[i] stop];
    }
    double now = CACurrentMediaTime();
    if (alive && !sliding && s.grounded && s.speed>1 && now>=nextStep) {
        [self play:FootStart+2*s.stepPair+foot];
        foot ^= 1;
        nextStep = now + fmax(0.19, fmin(0.5, 3.2/s.speed));
    }
    if (s.jamming!=status.jamming || s.cloakActive!=status.cloakActive || s.cloaked!=status.cloaked || s.shieldFlash!=status.shieldFlash || s.shieldActive!=status.shieldActive || s.wornPack!=status.wornPack ||
        s.chase.reticleDrop!=status.chase.reticleDrop || s.weapon!=status.weapon || s.ammo!=status.ammo || s.health!=status.health || (int)(s.energy*100)!=(int)(status.energy*100) ||
        (int)(s.cooldown*20)!=(int)(status.cooldown*20) || s.respawn!=status.respawn)
        self.needsDisplay = YES;
    status=s;
}
- (void)drawRect:(NSRect)rect {
    CGFloat cx=NSMidX(self.bounds), cy=NSMidY(self.bounds);
    NSDictionary *style=@{NSFontAttributeName:[NSFont monospacedDigitSystemFontOfSize:16 weight:NSFontWeightBold],
                          NSForegroundColorAttributeName:NSColor.whiteColor};
    if (status.health<=0) {
        [[NSColor colorWithRed:0.18 green:0.01 blue:0.01 alpha:0.55] setFill];
        NSRectFill(self.bounds);
        NSString *msg=[NSString stringWithFormat:@"Respawning in %.1f", fmax(0,status.respawn)];
        [msg drawAtPoint:NSMakePoint(cx-[msg sizeWithAttributes:style].width/2,cy) withAttributes:style];
        return;
    }
    if (status.shieldFlash>0) {
        NSColor *edge=[NSColor colorWithRed:0.2 green:0.8 blue:1 alpha:0.38*status.shieldFlash];
        NSGradient *pulse=[[NSGradient alloc] initWithStartingColor:[edge colorWithAlphaComponent:0] endingColor:edge];
        [pulse drawInRect:self.bounds relativeCenterPosition:NSZeroPoint];
    }
    if (status.wornPack==JammerPack)
        [images[status.jamming ? 18 : 17] drawInRect:NSMakeRect(91,59,40,40)];
    if (status.wornPack==CloakingPack) {
        [images[status.cloakActive ? 16 : 15] drawInRect:NSMakeRect(91,59,40,40)];
        if (status.cloakActive && !status.cloaked) [@"REVEALED" drawAtPoint:NSMakePoint(93,104) withAttributes:style];
    }
    if (status.wornPack==ShieldPack) {
        [images[status.shieldActive ? 14 : 13] drawInRect:NSMakeRect(91,59,40,40)];
    }
    // Same vertical projection as projectWorld in the terrain shader.
    cy -= status.chase.reticleDrop * chaseScale * cy;
    NSImage *reticle=images[status.weapon==4 ? 8 : status.weapon==3 ? 11 : status.weapon ? 7+status.weapon : 0];
    NSSize size=reticle.size;
    CGFloat scale=96/fmax(1,fmax(size.width,size.height));
    [reticle drawInRect:NSMakeRect(cx-size.width*scale/2,cy-size.height*scale/2,
                                   size.width*scale,size.height*scale)];
    [[NSColor colorWithWhite:0.05 alpha:0.75] setFill];
    NSRectFill(NSMakeRect(cx-2,cy-2,4,4));
    [NSColor.whiteColor setFill];
    NSRectFill(NSMakeRect(cx-1,cy-1,2,2));
    for (int i=0;i<2;i++) {
        CGFloat x=24+i*35, y=61;
        float fraction=i ? status.energy : status.health;
        [[NSColor colorWithWhite:0.04 alpha:0.77] setFill];
        NSRectFill(NSMakeRect(x,y,20,110));
        [(i ? NSColor.systemCyanColor : fraction<0.3 ? NSColor.systemRedColor : NSColor.systemGreenColor) setFill];
        NSRectFill(NSMakeRect(x+3,y+3,14,104*fraction));
        [images[1+i] drawInRect:NSMakeRect(x,y,20,110) fromRect:NSZeroRect operation:NSCompositingOperationSourceOver fraction:0.68];
        [images[3+i] drawInRect:NSMakeRect(x-2,y-29,24,24)];
    }
    CGFloat x=NSWidth(self.bounds)-126;
    [[NSColor colorWithWhite:0.05 alpha:0.78] setFill];
    NSRectFill(NSMakeRect(x,55,106,52));
    if (status.weapon==4) {
        [images[12] drawInRect:NSMakeRect(x+7,64,36,36)];
        [[NSString stringWithFormat:@"%.0f%%",status.energy*100] drawAtPoint:NSMakePoint(x+48,74) withAttributes:style];
        [NSColor.systemCyanColor setFill];
        NSRectFill(NSMakeRect(x,55,106*status.energy,3));
        return;
    }
    [images[status.weapon==3 ? 10 : 5+status.weapon] drawInRect:NSMakeRect(x+8,65,36,36)];
    [[NSString stringWithFormat:@"%02u",status.ammo] drawAtPoint:NSMakePoint(x+61,74) withAttributes:style];
    [NSColor.systemCyanColor setFill];
    NSRectFill(NSMakeRect(x,55,status.ammo ? 106*(1-status.cooldown/status.cycle) : 0,3));
}
@end
