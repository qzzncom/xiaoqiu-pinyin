// Core ML transport for the Nova v1 multifunction model. Each opaque handle is
// owned by one Rust worker. Decoding, attention masks and scoring stay in Rust.
#import <CoreML/CoreML.h>
#import <Foundation/Foundation.h>
#include <cstdio>
#include <cstring>

namespace {
constexpr size_t kHistory = 256;
constexpr size_t kHidden = 768;
constexpr size_t kWidth = 64;
constexpr size_t kPlanes = 12 * 12;
using Half = __fp16;

struct Function {
    MLModel *model;
    MLDictionaryFeatureProvider *features;
    MLMultiArray *tokens, *positions, *mask;
};

struct Session {
    MLMultiArray *keys, *values;
    Function fn;
    size_t width;
};

void explain(char *dst, size_t size, NSString *detail) {
    if (dst && size) std::snprintf(dst, size, "%s", detail.UTF8String ?: "Core ML error");
}

MLMultiArray *array(NSArray<NSNumber *> *shape, MLMultiArrayDataType type, NSError **error) {
    return [[MLMultiArray alloc] initWithShape:shape dataType:type error:error];
}

bool configure(Session &session, Function &fn, MLComputeUnits units, NSURL *url,
               NSUInteger width, NSError **error) {
    MLModelConfiguration *cfg = [MLModelConfiguration new];
    cfg.computeUnits = units;
    cfg.functionName = width == 24 ? @"b1_n24_kv256" : @"b3_n64_kv256";
    fn.model = [MLModel modelWithContentsOfURL:url configuration:cfg error:error];
    if (!fn.model) return false;
    fn.tokens = array(@[@1, @(width)], MLMultiArrayDataTypeInt32, error);
    fn.positions = array(@[@1, @(width)], MLMultiArrayDataTypeInt32, error);
    fn.mask = array(@[@1, @1, @(width), @(kHistory + width)], MLMultiArrayDataTypeFloat16, error);
    if (!fn.tokens || !fn.positions || !fn.mask) return false;
    fn.features = [[MLDictionaryFeatureProvider alloc] initWithDictionary:@{
        @"tok": fn.tokens, @"pos": fn.positions, @"attn_mask": fn.mask,
        @"k_cache": session.keys, @"v_cache": session.values
    } error:error];
    return fn.features != nil;
}

// Never assume a padded tensor is contiguous. The fixed-shape model has a
// packed layout. Reject an incompatible model before copying any bytes.
bool packed(MLMultiArray *a, NSArray<NSNumber *> *shape) {
    if (!a || a.dataType != MLMultiArrayDataTypeFloat16 || ![a.shape isEqualToArray:shape]) return false;
    NSArray<NSNumber *> *strides = a.strides;
    NSUInteger expected = 1;
    for (NSInteger i = (NSInteger)shape.count - 1; i >= 0; --i) {
        if (shape[i].integerValue > 1 && strides[i].unsignedIntegerValue != expected) return false;
        expected *= shape[i].unsignedIntegerValue;
    }
    return true;
}

void writeCache(MLMultiArray *cache, MLMultiArray *chunk, size_t offset, size_t n, size_t width) {
    auto *src = static_cast<const Half *>(chunk.dataPointer);
    auto *dst = static_cast<Half *>(cache.dataPointer) + offset * kWidth;
    for (size_t plane = 0; plane < kPlanes; ++plane) {
        std::memcpy(dst + plane * kHistory * kWidth, src + plane * width * kWidth,
                    n * kWidth * sizeof(Half));
    }
}
} // namespace

extern "C" void *xq_model_open(const char *path, bool gpu, char *err, size_t cap) {
    @autoreleasepool {
        Session *s = new Session{};
        @try {
            if (@available(macOS 15.0, *)) {
                NSError *error = nil;
                NSURL *url = [NSURL fileURLWithPath:[NSString stringWithUTF8String:path] isDirectory:YES];
                NSArray *shape = @[@12, @12, @(kHistory), @(kWidth)];
                s->keys = array(shape, MLMultiArrayDataTypeFloat16, &error);
                s->values = array(shape, MLMultiArrayDataTypeFloat16, &error);
                const auto units = gpu ? MLComputeUnitsCPUAndGPU : MLComputeUnitsCPUAndNeuralEngine;
                s->width = gpu ? 64 : 24;
                if (packed(s->keys, shape) && packed(s->values, shape) &&
                    configure(*s, s->fn, units, url, s->width, &error)) {
                    std::memset(s->keys.dataPointer, 0, s->keys.count * sizeof(Half));
                    std::memset(s->values.dataPointer, 0, s->values.count * sizeof(Half));
                    return s;
                }
                explain(err, cap, error.localizedDescription ?: @"Invalid Core ML input layout");
            } else {
                explain(err, cap, @"The multifunction language model needs macOS 15 or newer");
            }
        } @catch (NSException *exception) {
            explain(err, cap, exception.reason);
        }
        delete s;
        return nullptr;
    }
}

extern "C" void xq_model_close(void *handle) {
    @autoreleasepool { delete static_cast<Session *>(handle); }
}

extern "C" bool xq_model_predict(void *handle, size_t offset, size_t n, size_t width,
                                 const int32_t *tokens, const int32_t *positions,
                                 const uint16_t *mask, float *hidden, float *lse,
                                 char *err, size_t cap) {
    @autoreleasepool {
        @try {
            Session &s = *static_cast<Session *>(handle);
            Function &fn = s.fn;
            if (!fn.model || width != s.width || !n || n > width || offset > kHistory - n) {
                explain(err, cap, @"Invalid inference window");
                return false;
            }
            std::memcpy(fn.tokens.dataPointer, tokens, width * sizeof(int32_t));
            std::memcpy(fn.positions.dataPointer, positions, width * sizeof(int32_t));
            std::memcpy(fn.mask.dataPointer, mask, width * (width + kHistory) * sizeof(Half));
            NSError *error = nil;
            id<MLFeatureProvider> out = [fn.model predictionFromFeatures:fn.features error:&error];
            if (!out) {
                explain(err, cap, error.localizedDescription);
                return false;
            }
            MLMultiArray *k = [out featureValueForName:@"k_new"].multiArrayValue;
            MLMultiArray *v = [out featureValueForName:@"v_new"].multiArrayValue;
            MLMultiArray *h = [out featureValueForName:@"h_final"].multiArrayValue;
            MLMultiArray *z = [out featureValueForName:@"lse"].multiArrayValue;
            NSArray *shape = @[@12, @12, @(width), @(kWidth)];
            if (!packed(k, shape) || !packed(v, shape) ||
                !packed(h, @[@1, @(width), @(kHidden)]) || !packed(z, @[@1, @(width)])) {
                explain(err, cap, @"Invalid Core ML output layout");
                return false;
            }
            writeCache(s.keys, k, offset, n, width);
            writeCache(s.values, v, offset, n, width);
            auto *rows = static_cast<const Half *>(h.dataPointer);
            auto *normalizers = static_cast<const Half *>(z.dataPointer);
            for (size_t i = 0; i < n * kHidden; ++i) hidden[i] = rows[i];
            for (size_t i = 0; i < n; ++i) lse[i] = normalizers[i];
            return true;
        } @catch (NSException *exception) {
            explain(err, cap, exception.reason);
            return false;
        }
    }
}
