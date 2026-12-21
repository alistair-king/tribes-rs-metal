// Offscreen terrain regression. Run from the worktree root without game files.
// xcrun clang -fobjc-arc -framework Foundation -framework Metal tests/terrain.m -o target/terrain_pipeline
#import <Foundation/Foundation.h>
#import <Metal/Metal.h>

int main(void) {
    @autoreleasepool {
        id<MTLDevice> device=MTLCreateSystemDefaultDevice();
        if (!device) return 1;
        NSError *error=nil;
        NSString *source=[NSString stringWithContentsOfFile:@"native/terrain.metal"
            encoding:NSUTF8StringEncoding error:&error];
        if (!source) { NSLog(@"%@",error); return 2; }
        id<MTLLibrary> lib=[device newLibraryWithSource:source options:nil error:&error];
        if (!lib) { NSLog(@"%@",error); return 3; }
        MTLRenderPipelineDescriptor *p=[MTLRenderPipelineDescriptor new];
        p.vertexFunction=[lib newFunctionWithName:@"terrainVertex"];
        p.fragmentFunction=[lib newFunctionWithName:@"terrainFragment"];
        p.colorAttachments[0].pixelFormat=MTLPixelFormatRGBA8Unorm;
        id<MTLRenderPipelineState> pipeline=[device newRenderPipelineStateWithDescriptor:p error:&error];
        if (!pipeline) { NSLog(@"%@",error); return 4; }

        MTLTextureDescriptor *desc=[MTLTextureDescriptor texture2DDescriptorWithPixelFormat:
            MTLPixelFormatRGBA8Unorm width:32 height:32 mipmapped:NO];
        desc.storageMode=MTLStorageModeShared;
        desc.usage=MTLTextureUsageRenderTarget;
        id<MTLTexture> target=[device newTextureWithDescriptor:desc];
        desc.width=1; desc.height=1;
        desc.textureType=MTLTextureType2DArray;
        desc.usage=MTLTextureUsageShaderRead;
        desc.arrayLength=6;
        id<MTLTexture> tiles=[device newTextureWithDescriptor:desc];
        for (int i=0;i<6;i++) {
            uint8_t rgba[4]={i==4 ? 0 : 255, i==4 ? 255 : 0,0,255};
            [tiles replaceRegion:MTLRegionMake2D(0,0,1,1) mipmapLevel:0 slice:i
                withBytes:rgba bytesPerRow:4 bytesPerImage:4];
        }
        id<MTLBuffer> heights=[device newBufferWithLength:65536*4 options:MTLResourceStorageModeShared];
        id<MTLBuffer> weights=[device newBufferWithLength:65536*8 options:MTLResourceStorageModeShared];
        id<MTLBuffer> holes=[device newBufferWithLength:65536 options:MTLResourceStorageModeShared];
        // Look straight down at local cell (128,128), over two tiles west and one north.
        float frame[45][4]={
            {-1024,-1024,0,8},{-4092,2052,32,1},{1,0,0,0.1},{0,1,0,0},
            {0,0,-1,1},{0,0,0,200},{0,0,-1,400},{0},{1,1,1,0}
        };
        id<MTLCommandQueue> queue=[device newCommandQueue];
        for (unsigned pass=0;pass<3;pass++) {
            unsigned layer=pass==0 ? 0 : 4;
            for (unsigned i=0;i<65536;i++) {
                uint8_t *w=(uint8_t *)weights.contents+8*i;
                w[0]=0; w[layer]=255;
            }
            ((uint8_t *)holes.contents)[128*256+128]=pass==2;
            MTLRenderPassDescriptor *rp=[MTLRenderPassDescriptor renderPassDescriptor];
            rp.colorAttachments[0].texture=target;
            rp.colorAttachments[0].loadAction=MTLLoadActionClear;
            rp.colorAttachments[0].clearColor=MTLClearColorMake(0,0,1,1);
            rp.colorAttachments[0].storeAction=MTLStoreActionStore;
            id<MTLCommandBuffer> cmd=[queue commandBuffer];
            id<MTLRenderCommandEncoder> enc=[cmd renderCommandEncoderWithDescriptor:rp];
            [enc setRenderPipelineState:pipeline];
            [enc setVertexBuffer:heights offset:0 atIndex:0];
            [enc setVertexBytes:frame length:sizeof(frame) atIndex:1];
            [enc setVertexBuffer:weights offset:0 atIndex:2];
            [enc setVertexBuffer:holes offset:0 atIndex:3];
            [enc setFragmentBytes:frame length:sizeof(frame) atIndex:1];
            [enc setFragmentTexture:tiles atIndex:0];
            [enc drawPrimitives:MTLPrimitiveTypeTriangle vertexStart:0 vertexCount:256*256*6];
            [enc endEncoding];
            [cmd commit];
            [cmd waitUntilCompleted];
            if (cmd.error) { NSLog(@"%@",cmd.error); return 5; }
            uint8_t pixel[4]={0};
            [target getBytes:pixel bytesPerRow:4 fromRegion:MTLRegionMake2D(16,16,1,1) mipmapLevel:0];
            printf("pass %u RGB %u %u %u\n",pass,pixel[0],pixel[1],pixel[2]);
            for (unsigned i=0;i<3;i++) if (pixel[i]!=(pass==i ? 255 : 0)) return 6;
        }
    }
    return 0;
}
