#import <Foundation/Foundation.h>
#import <Metal/Metal.h>
#import <pthread/qos.h>

// The dedicated preview worker runs in response to input. Let macOS
// schedule it on an appropriate cluster, without pinning cores.
void nk_user_initiated(void) {
    pthread_set_qos_class_self_np(QOS_CLASS_USER_INITIATED, 0);
}

@interface NKMetalPreview : NSObject
@property(strong) id<MTLBuffer> linear, output;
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
        if (!p.queue || !p.linear || !p.output) return NULL;
        return (__bridge_retained void *)p;
    }
}

const uint8_t *nk_preview_render(void *handle, const float *cuts, const float *gains,
                                 const uint32_t *params, const uint8_t *seeds) {
    @autoreleasepool {
        NKMetalPreview *p = (__bridge NKMetalPreview *)handle;
        id<MTLCommandBuffer> command = [p.queue commandBuffer];
        id<MTLComputeCommandEncoder> encoder = [command computeCommandEncoder];
        if (!encoder) return NULL;
        command.label = @"NefKon RAW preview";
        [encoder setComputePipelineState:p.pipeline];
        [encoder setBuffer:p.linear offset:0 atIndex:0];
        [encoder setBuffer:p.output offset:0 atIndex:1];
        [encoder setBytes:cuts length:256*sizeof(float) atIndex:2];
        [encoder setBytes:gains length:3*sizeof(float) atIndex:3];
        [encoder setBytes:params length:3*sizeof(uint32_t) atIndex:4];
        [encoder setBytes:seeds length:1665 atIndex:5];
        NSUInteger lanes = p.pipeline.threadExecutionWidth;
        NSUInteger rows = MIN(8, p.pipeline.maxTotalThreadsPerThreadgroup / lanes);
        [encoder dispatchThreads:MTLSizeMake(params[0], params[1], 1)
           threadsPerThreadgroup:MTLSizeMake(lanes, rows, 1)];
        [encoder endEncoding];
        [command commit];
        [command waitUntilCompleted];
        return command.status == MTLCommandBufferStatusCompleted ? p.output.contents : NULL;
    }
}

void nk_preview_drop(void *handle) {
    @autoreleasepool {
        NKMetalPreview *p = (__bridge_transfer NKMetalPreview *)handle;
        (void)p;
    }
}
