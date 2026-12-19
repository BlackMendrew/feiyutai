#import <Foundation/Foundation.h>
#import <Vision/Vision.h>
#import <ImageIO/ImageIO.h>
#import <CoreGraphics/CoreGraphics.h>
#include <stdlib.h>
#include <string.h>

static char *feiyu_json_cstring(NSDictionary *dict) {
    NSError *jsonErr = nil;
    NSData *data = [NSJSONSerialization dataWithJSONObject:dict options:0 error:&jsonErr];
    if (!data) {
        const char *fallback = "{\"ok\":false,\"code\":\"HOST_INTERNAL_ERROR\",\"message\":\"Failed to serialize OCR JSON\"}";
        return strdup(fallback);
    }
    char *buf = (char *)malloc(data.length + 1);
    if (!buf) {
        return NULL;
    }
    memcpy(buf, data.bytes, data.length);
    buf[data.length] = '\0';
    return buf;
}

char *feiyu_macos_ocr_recognize(const char *image_path, const char *lang) {
    @autoreleasepool {
        if (!image_path || image_path[0] == '\0') {
            return feiyu_json_cstring(@{
                @"ok": @NO,
                @"code": @"INVALID_ARGUMENT",
                @"message": @"Empty image path passed to macOS Vision OCR"
            });
        }

        NSString *pathStr = [NSString stringWithUTF8String:image_path];
        NSURL *fileURL = [NSURL fileURLWithPath:pathStr];
        CGImageSourceRef source = CGImageSourceCreateWithURL((__bridge CFURLRef)fileURL, NULL);
        if (!source) {
            return feiyu_json_cstring(@{
                @"ok": @NO,
                @"code": @"INVALID_ARGUMENT",
                @"message": @"Failed to open image file for OCR"
            });
        }

        CGImageRef cgImage = CGImageSourceCreateImageAtIndex(source, 0, NULL);
        CFRelease(source);
        if (!cgImage) {
            return feiyu_json_cstring(@{
                @"ok": @NO,
                @"code": @"INVALID_ARGUMENT",
                @"message": @"Failed to decode image for OCR"
            });
        }

        size_t imgWidth = CGImageGetWidth(cgImage);
        size_t imgHeight = CGImageGetHeight(cgImage);

        VNRecognizeTextRequest *request = [[VNRecognizeTextRequest alloc] init];
        request.recognitionLevel = VNRequestTextRecognitionLevelAccurate;
        request.usesLanguageCorrection = YES;

        NSString *langStr = lang ? [NSString stringWithUTF8String:lang] : @"auto";
        if ([langStr isEqualToString:@"en"]) {
            request.recognitionLanguages = @[@"en-US"];
        } else {
            request.recognitionLanguages = @[@"zh-Hans", @"zh-Hant", @"en-US"];
        }

        VNImageRequestHandler *handler = [[VNImageRequestHandler alloc] initWithCGImage:cgImage options:@{}];
        NSError *ocrError = nil;
        BOOL ok = [handler performRequests:@[request] error:&ocrError];
        if (!ok || ocrError) {
            // Fallback to CPU-only inference for VMs / headless / restricted GPU contexts
            VNRecognizeTextRequest *cpuReq = [[VNRecognizeTextRequest alloc] init];
            cpuReq.recognitionLevel = VNRequestTextRecognitionLevelAccurate;
            cpuReq.usesLanguageCorrection = YES;
#pragma clang diagnostic push
#pragma clang diagnostic ignored "-Wdeprecated-declarations"
            cpuReq.usesCPUOnly = YES;
#pragma clang diagnostic pop
            cpuReq.recognitionLanguages = request.recognitionLanguages;
            NSError *cpuError = nil;
            VNImageRequestHandler *cpuHandler = [[VNImageRequestHandler alloc] initWithCGImage:cgImage options:@{}];
            ok = [cpuHandler performRequests:@[cpuReq] error:&cpuError];
            if (ok && !cpuError) {
                request = cpuReq;
                ocrError = nil;
            } else if (cpuError) {
                ocrError = cpuError;
            }
        }
        CGImageRelease(cgImage);

        if (!ok || ocrError) {
            NSString *msg = ocrError ? [NSString stringWithFormat:@"%@ (domain=%@, code=%ld)",
                                        ocrError.localizedDescription ?: @"unknown",
                                        ocrError.domain ?: @"",
                                        (long)ocrError.code]
                                     : @"macOS Vision OCR failed";
            return feiyu_json_cstring(@{
                @"ok": @NO,
                @"code": @"HOST_INTERNAL_ERROR",
                @"message": msg
            });
        }

        NSMutableArray *blocks = [NSMutableArray array];
        NSMutableArray *lines = [NSMutableArray array];

        for (VNRecognizedTextObservation *obs in request.results) {
            NSArray<VNRecognizedText *> *candidates = [obs topCandidates:1];
            if (candidates.count == 0) {
                continue;
            }
            VNRecognizedText *top = candidates[0];
            NSString *text = top.string ?: @"";
            if (text.length == 0) {
                continue;
            }
            [lines addObject:text];

            CGRect norm = obs.boundingBox;
            double x = norm.origin.x * (double)imgWidth;
            double w = norm.size.width * (double)imgWidth;
            double h = norm.size.height * (double)imgHeight;
            double y = (1.0 - norm.origin.y - norm.size.height) * (double)imgHeight;

            [blocks addObject:@{
                @"text": text,
                @"confidence": @(top.confidence),
                @"box": @{
                    @"x": @(llround(x)),
                    @"y": @(llround(y)),
                    @"width": @(llround(w)),
                    @"height": @(llround(h))
                }
            }];
        }

        NSString *fullText = [lines componentsJoinedByString:@"\n"];
        return feiyu_json_cstring(@{
            @"ok": @YES,
            @"text": fullText,
            @"blocks": blocks
        });
    }
}

void feiyu_macos_ocr_free(char *ptr) {
    if (ptr) {
        free(ptr);
    }
}
