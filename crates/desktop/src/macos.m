#import <AppKit/AppKit.h>
#import <AVFoundation/AVFoundation.h>
#import <ImageIO/ImageIO.h>

// ImageIO can subsample a JPEG while decoding. Only the gallery uses this
// path. Work runs on long-lived Rust workers without an AppKit event loop.
bool nk_jpeg_thumbnail(const char *path, uint8_t *rgba, size_t edge, size_t *size) {
    @autoreleasepool {
        NSURL *url = [NSURL fileURLWithFileSystemRepresentation:path isDirectory:NO relativeToURL:nil];
        NSDictionary *options = @{
            (__bridge NSString *)kCGImageSourceShouldCache: @NO,
            (__bridge NSString *)kCGImageSourceCreateThumbnailFromImageAlways: @YES,
            (__bridge NSString *)kCGImageSourceCreateThumbnailWithTransform: @YES,
            (__bridge NSString *)kCGImageSourceThumbnailMaxPixelSize: @(edge)
        };
        CGImageSourceRef source = CGImageSourceCreateWithURL((__bridge CFURLRef)url,
                                                            (__bridge CFDictionaryRef)options);
        if (!source) return false;
        CGImageRef image = NULL;
        CFStringRef type = CGImageSourceGetType(source);
        if (type && CFEqual(type, CFSTR("public.jpeg"))) {
            image = CGImageSourceCreateThumbnailAtIndex(source, 0, (__bridge CFDictionaryRef)options);
        }
        CFRelease(source);
        if (!image) return false;

        size_t w = CGImageGetWidth(image), h = CGImageGetHeight(image);
        bool ok = false;
        if (w && h && w <= edge && h <= edge) {
            CGColorSpaceRef space = CGColorSpaceCreateWithName(kCGColorSpaceSRGB);
            if (space) {
                CGContextRef ctx = CGBitmapContextCreate(rgba, w, h, 8, w * 4, space,
                    kCGImageAlphaPremultipliedLast | kCGBitmapByteOrder32Big);
                CGColorSpaceRelease(space);
                if (ctx) {
                    CGContextDrawImage(ctx, CGRectMake(0, 0, w, h), image);
                    CGContextRelease(ctx);
                    size[0] = w;
                    size[1] = h;
                    ok = true;
                }
            }
        }
        CGImageRelease(image);
        return ok;
    }
}

// The workspace uses a top-left origin. AppKit reports logical points from
// the bottom-left of the primary screen, including on mixed-DPI desktops.
static void read_rect(NSRect r, int32_t *out) {
    out[0] = lround(NSMinX(r));
    out[1] = lround(NSMaxY(NSScreen.screens.firstObject.frame) - NSMaxY(r));
    out[2] = lround(r.size.width);
    out[3] = lround(r.size.height);
}

size_t nk_screens(int32_t *out, size_t capacity) {
    if (!NSThread.isMainThread) return 0;
    @autoreleasepool {
        NSArray<NSScreen *> *screens = NSScreen.screens;
        for (size_t i = 0; i < MIN(capacity, screens.count); ++i)
            read_rect(screens[i].visibleFrame, out + 4 * i);
        return screens.count;
    }
}

bool nk_window(const char *name, int32_t *rect, bool move) {
    if (!NSThread.isMainThread) return false;
    @autoreleasepool {
        NSString *title = [NSString stringWithUTF8String:name];
        for (NSWindow *window in NSApp.windows) {
            if (!window.isVisible || ![window.title isEqualToString:title]) continue;
            if (move) {
                if ((window.styleMask & NSWindowStyleMaskFullScreen) || rect[2] <= 0 || rect[3] <= 0)
                    return false;
                CGFloat y = NSMaxY(NSScreen.screens.firstObject.frame) - rect[1] - rect[3];
                [window setFrame:NSMakeRect(rect[0], y, rect[2], rect[3]) display:YES];
            } else {
                read_rect(window.frame, rect);
            }
            return true;
        }
        return false;
    }
}

// Each slideshow owns its own player; AVAudioPlayer loops without polling.
void *nk_music_start(const char *path) {
    @autoreleasepool {
        NSURL *url = [NSURL fileURLWithFileSystemRepresentation:path isDirectory:NO relativeToURL:nil];
        AVAudioPlayer *player = [[AVAudioPlayer alloc] initWithContentsOfURL:url error:NULL];
        player.numberOfLoops = -1;
        if (![player play]) return NULL;
        return (__bridge_retained void *)player;
    }
}

bool nk_music_set_playing(void *handle, bool play) {
    @autoreleasepool {
        AVAudioPlayer *player = (__bridge AVAudioPlayer *)handle;
        if (play) return [player play];
        [player pause];
        return true;
    }
}

void nk_music_stop(void *handle) {
    @autoreleasepool {
        AVAudioPlayer *player = (__bridge_transfer AVAudioPlayer *)handle;
        [player stop];
    }
}
