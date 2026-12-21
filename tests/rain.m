// Offline Metal check from the worktree root. No game files required.
// xcrun clang -fobjc-arc -framework Metal -framework Foundation tests/rain.m -o /tmp/tribes-rain-check
#import <Foundation/Foundation.h>
#import <Metal/Metal.h>

int main(void) {
    @autoreleasepool {
        id<MTLDevice> device=MTLCreateSystemDefaultDevice();
        if (!device) return 1;
        NSError *error=nil;
        NSString *shader=[NSString stringWithContentsOfFile:@"native/terrain.metal"
            encoding:NSUTF8StringEncoding error:&error];
        if (!shader) { NSLog(@"%@",error); return 2; }
        // Grid origin 0, spacing 8. A river covers only the first two cells.
        NSString *probe=@"\nkernel void probe(device float2 *out [[buffer(0)]],"
            " constant Frame &f [[buffer(1)]], device const float *roofs [[buffer(2)]],"
            " device const float *heights [[buffer(3)]], device const uchar *holes [[buffer(4)]],"
            " uint i [[thread_position_in_grid]]) {"
            " const float2 points[]={float2(1,1),float2(2,1),float2(12,1),"
            " float2(16,1),float2(26,2),float2(30,6),float2(33,1),float2(1,8),float2(45,1),float2(48,1)};"
            " RainSurface hit=rainSurface(points[i],f,roofs,heights,holes);"
            " out[i]=float2(hit.height,float(hit.water)); }";
        id<MTLLibrary> lib=[device newLibraryWithSource:[shader stringByAppendingString:probe]
            options:nil error:&error];
        if (!lib) { NSLog(@"%@",error); return 3; }
        id<MTLComputePipelineState> pipeline=[device newComputePipelineStateWithFunction:
            [lib newFunctionWithName:@"probe"] error:&error];
        if (!pipeline) { NSLog(@"%@",error); return 4; }
        const float expected[]={5,12,8,14,6,12,-INFINITY,0,21,0};
        const NSUInteger count=sizeof(expected)/sizeof(expected[0]);
        id<MTLBuffer> out=[device newBufferWithLength:count*2*sizeof(float) options:MTLResourceStorageModeShared];
        id<MTLBuffer> roofs=[device newBufferWithLength:2048*2048*sizeof(float) options:MTLResourceStorageModeShared];
        id<MTLBuffer> heights=[device newBufferWithLength:65536*sizeof(float) options:MTLResourceStorageModeShared];
        id<MTLBuffer> holes=[device newBufferWithLength:65536 options:MTLResourceStorageModeShared];
        float *roof=roofs.contents;
        for (int i=0;i<2048*2048;i++) roof[i]=-INFINITY;
        roof[1025*2048+1026]=12;
        float *h=heights.contents;
        h[2]=16;
        h[3]=4; h[4]=8; h[259]=8; h[260]=16;
        ((uint8_t *)holes.contents)[4]=1;
        float frame[45][4]={0};
        frame[0][3]=8;
        frame[13][2]=5;
        frame[14][0]=16; frame[14][1]=8;
        frame[17][0]=40; frame[17][2]=21;
        frame[18][0]=8; frame[18][1]=8;
        id<MTLCommandQueue> queue=[device newCommandQueue];
        id<MTLCommandBuffer> cmd=[queue commandBuffer];
        id<MTLComputeCommandEncoder> enc=[cmd computeCommandEncoder];
        [enc setComputePipelineState:pipeline];
        [enc setBuffer:out offset:0 atIndex:0];
        [enc setBytes:frame length:sizeof(frame) atIndex:1];
        [enc setBuffer:roofs offset:0 atIndex:2];
        [enc setBuffer:heights offset:0 atIndex:3];
        [enc setBuffer:holes offset:0 atIndex:4];
        [enc dispatchThreads:MTLSizeMake(count,1,1) threadsPerThreadgroup:MTLSizeMake(count,1,1)];
        [enc endEncoding];
        [cmd commit];
        [cmd waitUntilCompleted];
        if (cmd.error) { NSLog(@"%@",cmd.error); return 5; }
        const float *result=out.contents;
        for (unsigned i=0;i<count;i++) {
            printf("sample %u height %g water %g\n",i,result[i*2],result[i*2+1]);
            if (result[i*2]!=expected[i] || result[i*2+1]!=(i==0 || i==8)) return 6;
        }
    }
}
