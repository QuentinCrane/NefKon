#import <Foundation/Foundation.h>
#import <Metal/Metal.h>
#include <arm_neon.h>
#include <math.h>
#import <pthread/qos.h>
#include <stdatomic.h>

// The dedicated preview worker runs in response to input. Let macOS
// schedule it on an appropriate cluster, without pinning cores.
void nk_user_initiated(void) {
    pthread_set_qos_class_self_np(QOS_CLASS_USER_INITIATED, 0);
}

@interface NKMetalPreview : NSObject
@property(strong) id<MTLBuffer> linear, output, table, bins;
@property(strong) id<MTLComputePipelineState> pipeline;
@property(assign) size_t capacity;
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

// Check the source while copying it into unified memory. Magnitudes of
// finite IEEE 754 values sort below infinity as unsigned integers. Integer
// max also catches NaNs, including when only one SIMD lane is invalid.
static bool copy_finite_slice(float *restrict dst, const float *restrict src, size_t count) {
    uint32x4_t maximum = vdupq_n_u32(0);
    size_t i = 0;
    for (; i + 16 <= count; i += 16) {
        float32x4x4_t v = vld1q_f32_x4(src + i);
        vst1q_f32_x4(dst + i, v);
        uint32x4_t a = vmaxq_u32(vreinterpretq_u32_f32(vabsq_f32(v.val[0])),
                                vreinterpretq_u32_f32(vabsq_f32(v.val[1])));
        uint32x4_t b = vmaxq_u32(vreinterpretq_u32_f32(vabsq_f32(v.val[2])),
                                vreinterpretq_u32_f32(vabsq_f32(v.val[3])));
        maximum = vmaxq_u32(maximum, vmaxq_u32(a, b));
    }
    if (vmaxvq_u32(maximum) >= 0x7f800000u) return false;
    for (; i < count; i++) {
        if (!isfinite(src[i])) return false;
        dst[i] = src[i];
    }
    return true;
}

static bool copy_finite(float *restrict dst, const float *restrict src, size_t count) {
    if (count < 262144) {
        return copy_finite_slice(dst, src, count);
    }
    // 4 chunks match Apple Silicon P-core count without spilling onto E-cores.
    const size_t chunks = 4;
    const size_t chunk = ((count / chunks) + 15) & ~(size_t)15;
    _Atomic bool failed = false;
    _Atomic bool *failed_ptr = &failed;
    dispatch_apply(chunks, dispatch_get_global_queue(QOS_CLASS_USER_INITIATED, 0), ^(size_t idx) {
        size_t start = idx * chunk;
        if (start >= count) return;
        size_t end = start + chunk;
        if (end > count) end = count;
        if (!copy_finite_slice(dst + start, src + start, end - start)) {
            atomic_store_explicit(failed_ptr, true, memory_order_relaxed);
        }
    });
    return !atomic_load_explicit(&failed, memory_order_relaxed);
}

// Create this queue on the preview worker and reuse it between photos.
// The background task only warms the compute pipeline.
static id<MTLCommandQueue> previewQueue;

void *nk_preview_new(const char *shader, const float *linear, size_t pixels) {
    @autoreleasepool {
        id<MTLComputePipelineState> state = pipeline(shader);
        if (!state || state.maxTotalThreadsPerThreadgroup < 256) return NULL;
        static dispatch_once_t once;
        dispatch_once(&once, ^{ previewQueue = [state.device newCommandQueue]; });
        if (!previewQueue) return NULL;
        NKMetalPreview *p = [NKMetalPreview new];
        p.pipeline = state;
        p.capacity = pixels;
        p.linear = [state.device newBufferWithLength:pixels*3*sizeof(float) options:MTLResourceStorageModeShared];
        if (!p.linear || !copy_finite(p.linear.contents, linear, pixels * 3)) return NULL;
        p.output = [state.device newBufferWithLength:pixels*4 options:MTLResourceStorageModeShared];
        p.table = [state.device newBufferWithLength:1665*sizeof(uint32_t) options:MTLResourceStorageModeShared];
        p.bins = [state.device newBufferWithLength:768*sizeof(uint32_t) options:MTLResourceStorageModeShared];
        if (!p.output || !p.table || !p.bins) return NULL;
        return (__bridge_retained void *)p;
    }
}

bool nk_preview_update(void *handle, const float *linear, size_t pixels) {
    @autoreleasepool {
        NKMetalPreview *p = (__bridge NKMetalPreview *)handle;
        if (pixels > p.capacity) {
            id<MTLDevice> device = p.pipeline.device;
            id<MTLBuffer> nextLinear = [device newBufferWithLength:pixels*3*sizeof(float) options:MTLResourceStorageModeShared];
            id<MTLBuffer> nextOutput = [device newBufferWithLength:pixels*4 options:MTLResourceStorageModeShared];
            if (!nextLinear || !nextOutput) return false;
            p.linear = nextLinear;
            p.output = nextOutput;
            p.capacity = pixels;
        }
        return copy_finite(p.linear.contents, linear, pixels * 3);
    }
}

const uint8_t *nk_preview_render(void *handle, const uint32_t *table, const float *gains,
                                 const uint32_t *params, uint32_t *counts) {
    @autoreleasepool {
        NKMetalPreview *p = (__bridge NKMetalPreview *)handle;
        id<MTLCommandBuffer> command = [previewQueue commandBuffer];
        id<MTLComputeCommandEncoder> encoder = [command computeCommandEncoder];
        if (!encoder) return NULL;
        command.label = @"NefKon RAW preview";
        [encoder setComputePipelineState:p.pipeline];
        [encoder setBuffer:p.linear offset:0 atIndex:0];
        [encoder setBuffer:p.output offset:0 atIndex:1];
        if (table) {
            memcpy(p.table.contents, table, 1665*sizeof(uint32_t));
        }
        [encoder setBuffer:p.table offset:0 atIndex:2];
        [encoder setBytes:gains length:3*sizeof(float) atIndex:3];
        [encoder setBytes:params length:3*sizeof(uint32_t) atIndex:4];
        memset(p.bins.contents, 0, 768*sizeof(uint32_t));
        [encoder setBuffer:p.bins offset:0 atIndex:5];
        [encoder dispatchThreadgroups:MTLSizeMake((params[0]+15)/16, (params[1]+127)/128, 1)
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
