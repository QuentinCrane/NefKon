#import <Foundation/Foundation.h>
#import <Metal/Metal.h>
#import <pthread/qos.h>

// The dedicated preview worker runs in response to input. Let macOS
// schedule it on an appropriate cluster, without pinning cores.
void nk_user_initiated(void) {
    pthread_set_qos_class_self_np(QOS_CLASS_USER_INITIATED, 0);
}

@interface NKMetalPreview : NSObject
@property(strong) id<MTLBuffer> linear, output, table, bins;
@property(strong) id<MTLCommandQueue> queue;
@property(strong) id<MTLComputePipelineState> pipeline;
@end
@implementation NKMetalPreview
@end

// Compile once per process with the system driver, without an Xcode Metal toolchain.
static id<MTLComputePipelineState> pipeline(const char *shader) {
    static id<MTLComputePipelineState> state;
    static dispatch_once_t once;
    dispatch_once(&once, ^{
        id<MTLDevice> device = MTLCreateSystemDefaultDevice();
        if (!device) return;
        if (@available(macOS 10.15, *)) {
            if (!device.hasUnifiedMemory) return;
        }
        MTLCompileOptions *options = [MTLCompileOptions new];
#if __MAC_OS_X_VERSION_MAX_ALLOWED >= 150000
        if (@available(macOS 15.0, *)) {
            options.mathMode = MTLMathModeSafe;
        } else
#endif
        {
#pragma clang diagnostic push
#pragma clang diagnostic ignored "-Wdeprecated-declarations"
            options.fastMathEnabled = NO; // macOS 11–14
#pragma clang diagnostic pop
        }
        NSString *source = [NSString stringWithUTF8String:shader];
        NSError *error = nil;
        id<MTLLibrary> lib = [device newLibraryWithSource:source options:options error:&error];
        id<MTLFunction> fn = [lib newFunctionWithName:@"raw_preview"];
        if (fn) state = [device newComputePipelineStateWithFunction:fn error:&error];
        if (!state) NSLog(@"NefKon Metal preview unavailable: %@", error);
    });
    return state;
}

void nk_preview_warm(const char *shader) {
    // Compile alongside the first RAW decode. shader points to static data.
    static dispatch_once_t once;
    dispatch_once(&once, ^{
        dispatch_async(dispatch_get_global_queue(QOS_CLASS_USER_INITIATED, 0), ^{
            @autoreleasepool { (void)pipeline(shader); }
        });
    });
}

void *nk_preview_new(const char *shader, const float *linear, size_t pixels) {
    @autoreleasepool {
        id<MTLComputePipelineState> state = pipeline(shader);
        if (!state) return NULL;
        NKMetalPreview *p = [NKMetalPreview new];
        p.pipeline = state;
        p.queue = [state.device newCommandQueue];
        p.linear = [state.device newBufferWithBytes:linear length:pixels*12 options:MTLResourceStorageModeShared];
        p.output = [state.device newBufferWithLength:pixels*4 options:MTLResourceStorageModeShared];
        p.table = [state.device newBufferWithLength:1665*sizeof(uint32_t) options:MTLResourceStorageModeShared];
        p.bins = [state.device newBufferWithLength:768*sizeof(uint32_t) options:MTLResourceStorageModeShared];
        if (!p.queue || !p.linear || !p.output || !p.table || !p.bins || state.maxTotalThreadsPerThreadgroup < 256) return NULL;
        return (__bridge_retained void *)p;
    }
}

const uint8_t *nk_preview_render(void *handle, const uint32_t *table, const float *gains,
                                 const uint32_t *params, uint32_t *counts) {
    @autoreleasepool {
        NKMetalPreview *p = (__bridge NKMetalPreview *)handle;
        id<MTLCommandBuffer> command = [p.queue commandBuffer];
        id<MTLComputeCommandEncoder> encoder = [command computeCommandEncoder];
        if (!encoder) return NULL;
        command.label = @"NefKon RAW preview";
        [encoder setComputePipelineState:p.pipeline];
        [encoder setBuffer:p.linear offset:0 atIndex:0];
        [encoder setBuffer:p.output offset:0 atIndex:1];
        memcpy(p.table.contents, table, 1665*sizeof(uint32_t));
        [encoder setBuffer:p.table offset:0 atIndex:2];
        [encoder setBytes:gains length:3*sizeof(float) atIndex:3];
        [encoder setBytes:params length:3*sizeof(uint32_t) atIndex:4];
        memset(p.bins.contents, 0, 768*sizeof(uint32_t));
        [encoder setBuffer:p.bins offset:0 atIndex:5];
        [encoder dispatchThreadgroups:MTLSizeMake((params[0]+63)/64, (params[1]+31)/32, 1)
                threadsPerThreadgroup:MTLSizeMake(256, 1, 1)];
        [encoder endEncoding];
        [command commit];
        [command waitUntilCompleted];
        if (command.status != MTLCommandBufferStatusCompleted) return NULL;
        memcpy(counts, p.bins.contents, 768*sizeof(uint32_t));
        return p.output.contents;
    }
}

void nk_preview_drop(void *handle) {
    @autoreleasepool {
        NKMetalPreview *p = (__bridge_transfer NKMetalPreview *)handle;
        (void)p;
    }
}

void nk_utility(void) {
    pthread_set_qos_class_self_np(QOS_CLASS_UTILITY, 0);
}
