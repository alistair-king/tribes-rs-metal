// Offline macOS check. Requires the system audio units, no game files.
// xcrun clang -fobjc-arc -I native -framework AVFoundation -framework Foundation tests/room.m -o /tmp/roomcheck
#import <AVFoundation/AVFoundation.h>
#import "room.h"

static NSData *tones(void) {
    const int n=22050;
    NSMutableData *wave=[NSMutableData dataWithLength:44+n*2];
    uint8_t *w=wave.mutableBytes;
    memcpy(w,"RIFF",4);
    memcpy(w+8,"WAVEfmt ",8);
    memcpy(w+36,"data",4);
    uint32_t size=36+2*n, format[]={16,1|(1<<16),n,n*2,2|(16<<16)}, length=n*2;
    memcpy(w+4,&size,4);
    memcpy(w+16,format,sizeof(format));
    memcpy(w+40,&length,4);
    for (int i=0;i<n;i++) {
        double t=2*M_PI*i/n;
        int16_t sample=8000*(sin(200*t)+sin(5000*t));
        memcpy(w+44+i*2,&sample,2);
    }
    return wave;
}

static double amplitude(float *samples, int frequency) {
    double a=0,b=0;
    for (int j=0;j<4800;j++) {
        double t=2*M_PI*frequency*j/48000;
        a+=samples[j]*cos(t);
        b+=samples[j]*sin(t);
    }
    return hypot(a,b)/2400;
}

int main(void) {
    @autoreleasepool {
        RoomMixer *room=[[RoomMixer alloc] initWithLevel:0.6];
        AVAudioEngine *engine=room.engine;
        NSError *error=nil;
        AVAudioFormat *format=[[AVAudioFormat alloc] initStandardFormatWithSampleRate:48000 channels:2];
        if (![engine enableManualRenderingMode:AVAudioEngineManualRenderingModeOffline
                 format:format maximumFrameCount:4800 error:&error]) { NSLog(@"%@",error); return 1; }
        GameVoice *voice=[[GameVoice alloc] initWithData:tones() engine:engine bus:room.bus];
        assert(voice);
        voice.numberOfLoops=-1;
        voice.volume=1;
        if (![engine startAndReturnError:&error]) { NSLog(@"%@",error); return 2; }
        [voice play];
        AVAudioPCMBuffer *output=[[AVAudioPCMBuffer alloc] initWithPCMFormat:format frameCapacity:4800];
        for (int pass=0;pass<4;pass++) {
            BOOL wet=pass==1 || pass==2;
            int side=pass<2 ? 0 : 1;
            [room setWater:wet stone:0 hall:0];
            voice.pan=side ? 0.8 : -0.8;
            // Let tails decay and run well past the one-second loop point.
            for (int k=0;k<8;k++) {
                if ([engine renderOffline:4800 toBuffer:output error:&error]!=AVAudioEngineManualRenderingStatusSuccess) {
                    NSLog(@"%@",error);
                    return 3;
                }
            }
            assert(output.frameLength==4800);
            double low=amplitude(output.floatChannelData[side],200);
            double high=amplitude(output.floatChannelData[side],5000);
            printf("%s %s 200 Hz %.4f 5000 Hz %.4f\n",wet?"wet":"dry",side?"right":"left",low,high);
            assert(low>0.15 && low<0.3);
            assert(low>2*amplitude(output.floatChannelData[1-side],200));
            assert(wet ? high<low*0.3 : fabs(high-low)<0.01);
        }
        [voice stop];
        double tails[2]={0};
        for (int hall=0;hall<2;hall++) {
            [room setWater:0 stone:hall?0:0.4 hall:hall?0.4:0];
            [voice play];
            for (int i=0;i<12;i++) {
                if (i==6) [voice stop];
                if ([engine renderOffline:4800 toBuffer:output error:&error]!=AVAudioEngineManualRenderingStatusSuccess) return 4;
                if (i>=7) {
                    for (int j=0;j<4800;j++) {
                        double v=output.floatChannelData[1][j];
                        tails[hall]+=v*v;
                    }
                }
            }
            printf("%s tail energy %.6f\n",hall?"hall":"stone",tails[hall]);
            assert(tails[hall]>0.000001);
        }
        assert(fabs(tails[0]-tails[1])>0.000001);
        [engine stop];
    }
}
