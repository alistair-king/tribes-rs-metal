// xcrun clang -fobjc-arc -framework Foundation -framework Metal tests/turret.m -o target/turret_pipeline
#import <Foundation/Foundation.h>
#import <Metal/Metal.h>

// Exercise the production vertex shader on overlapping intact and wreck meshes.
// Additive output exposes either a double draw (yellow) or a missing draw (black).
int main(void) {
    @autoreleasepool {
        id<MTLDevice> device=MTLCreateSystemDefaultDevice();
        NSError *error=nil;
        NSString *source=[NSString stringWithContentsOfFile:@"native/terrain.metal"
            encoding:NSUTF8StringEncoding error:&error];
        if (!source || !device) return 1;
        source=[source stringByAppendingString:
            @"\nfragment float4 checkTurret(BuildingVertex v [[stage_in]]) {"
             "return v.layer ? float4(0,1,0,1) : float4(1,0,0,1); }"];
        id<MTLLibrary> lib=[device newLibraryWithSource:source options:nil error:&error];
        if (!lib) { NSLog(@"%@",error); return 2; }
        MTLRenderPipelineDescriptor *p=[MTLRenderPipelineDescriptor new];
        p.vertexFunction=[lib newFunctionWithName:@"buildingVertex"];
        p.fragmentFunction=[lib newFunctionWithName:@"checkTurret"];
        p.colorAttachments[0].pixelFormat=MTLPixelFormatRGBA8Unorm;
        p.colorAttachments[0].blendingEnabled=YES;
        p.colorAttachments[0].destinationRGBBlendFactor=MTLBlendFactorOne;
        id<MTLRenderPipelineState> pipeline=[device newRenderPipelineStateWithDescriptor:p error:&error];
        if (!pipeline) { NSLog(@"%@",error); return 3; }
        MTLTextureDescriptor *desc=[MTLTextureDescriptor texture2DDescriptorWithPixelFormat:
            MTLPixelFormatRGBA8Unorm width:16 height:16 mipmapped:NO];
        desc.storageMode=MTLStorageModeShared;
        desc.usage=MTLTextureUsageRenderTarget;
        id<MTLTexture> target=[device newTextureWithDescriptor:desc];
        MTLRenderPassDescriptor *pass=[MTLRenderPassDescriptor renderPassDescriptor];
        pass.colorAttachments[0].texture=target;
        pass.colorAttachments[0].loadAction=MTLLoadActionClear;
        pass.colorAttachments[0].storeAction=MTLStoreActionStore;
        float frame[44][4]={{0},{0,0,0,1},{1,0,0,0.1},{0,1,0,0},{0,0,-1,1},{0},{0,0,-1,400}};
        float mesh[6][12]={0};
        for (int i=0;i<6;i++) {
            mesh[i][0]=(i%3)-1;
            mesh[i][1]=i%3==1 ? 1 : -1;
            mesh[i][2]=-1;
            mesh[i][3]=i/3;
            mesh[i][7]=i<3 ? 2 : 2.5;
            mesh[i][10]=1;
        }
        id<MTLCommandQueue> queue=[device newCommandQueue];
        for (int step=0;step<6;step++) {
            int i=step%3;
            if (step==3) {
                for (int v=0;v<6;v++) mesh[v][7]=v<3 ? -2048 : -2049;
            }
            float joint[8]={0,0,0,1,0,0,0,i==1 ? 2 : 1};
            id<MTLCommandBuffer> command=[queue commandBuffer];
            id<MTLRenderCommandEncoder> enc=[command renderCommandEncoderWithDescriptor:pass];
            [enc setRenderPipelineState:pipeline];
            [enc setVertexBytes:mesh length:sizeof(mesh) atIndex:0];
            [enc setVertexBytes:frame length:sizeof(frame) atIndex:1];
            float zeros[32]={0};
            for (int j=3;j<10;j++) [enc setVertexBytes:zeros length:sizeof(zeros) atIndex:j];
            if (step>=3) {
                unsigned blink[4]={0,0,1,0}, power[2]={1,i==1};
                [enc setVertexBytes:blink length:sizeof(blink) atIndex:6];
                [enc setVertexBytes:power length:sizeof(power) atIndex:8];
            }
            [enc setVertexBytes:joint length:sizeof(joint) atIndex:10];
            [enc drawPrimitives:MTLPrimitiveTypeTriangle vertexStart:0 vertexCount:6];
            [enc endEncoding];
            [command commit];
            [command waitUntilCompleted];
            if (command.error) { NSLog(@"%@",command.error); return 4; }
            unsigned char rgb[4];
            [target getBytes:rgb bytesPerRow:4 fromRegion:MTLRegionMake2D(8,8,1,1) mipmapLevel:0];
            printf("%s state %d RGB %u %u %u\n",step<3 ? "turret" : "station",i,rgb[0],rgb[1],rgb[2]);
            if (rgb[i%2]!=255 || rgb[1-i%2]!=0) return 5;
        }
        // A world-space repair beam should connect its two projected ends.
        // Use solid red for the shaft and green for the two flares.
        p.vertexFunction=[lib newFunctionWithName:@"repairVertex"];
        p.fragmentFunction=[lib newFunctionWithName:@"effectFragment"];
        pipeline=[device newRenderPipelineStateWithDescriptor:p error:&error];
        if (!pipeline) { NSLog(@"%@",error); return 6; }
        MTLTextureDescriptor *tiles=[MTLTextureDescriptor texture2DDescriptorWithPixelFormat:
            MTLPixelFormatRGBA8Unorm width:1 height:1 mipmapped:NO];
        tiles.textureType=MTLTextureType2DArray;
        tiles.arrayLength=72;
        tiles.storageMode=MTLStorageModeShared;
        id<MTLTexture> images=[device newTextureWithDescriptor:tiles];
        unsigned char colors[2][4]={{255,0,0,255},{0,255,0,255}};
        for (int i=0;i<2;i++) [images replaceRegion:MTLRegionMake2D(0,0,1,1) mipmapLevel:0
            slice:70+i withBytes:colors[i] bytesPerRow:4 bytesPerImage:4];
        float gun[4]={0,1.25,0,0}, params[8]={0,0,0,0,0.20,8,1,1};
        float ends[8]={-0.625,0,-1,1,0.625,0,-1,1.25};
        id<MTLCommandBuffer> command=[queue commandBuffer];
        id<MTLRenderCommandEncoder> enc=[command renderCommandEncoderWithDescriptor:pass];
        [enc setRenderPipelineState:pipeline];
        [enc setVertexBytes:frame length:sizeof(frame) atIndex:1];
        [enc setVertexBytes:gun length:sizeof(gun) atIndex:2];
        [enc setVertexBytes:params length:sizeof(params) atIndex:3];
        [enc setVertexBytes:ends length:sizeof(ends) atIndex:4];
        [enc setFragmentTexture:images atIndex:0];
        [enc drawPrimitives:MTLPrimitiveTypeTriangle vertexStart:0 vertexCount:6 instanceCount:10];
        [enc endEncoding];
        [command commit];
        [command waitUntilCompleted];
        if (command.error) { NSLog(@"%@",command.error); return 7; }
        unsigned char row[16][4];
        [target getBytes:row bytesPerRow:sizeof(row) fromRegion:MTLRegionMake2D(0,8,16,1) mipmapLevel:0];
        printf("repair beam left %u middle %u right %u\n",row[3][1],row[8][0],row[13][1]);
        if (row[3][1]<230 || row[8][0]!=255 || row[13][1]<230 || row[0][0] || row[15][1]) return 8;
    }
    return 0;
}
