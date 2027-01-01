#import <AppKit/AppKit.h>
#import <AVFoundation/AVFoundation.h>
#import <ImageIO/ImageIO.h>

// Read only the host accessibility preference. AppKit access stays on the UI thread.
// -1 is unknown: do not invent a preference if unavailable.
int nk_reduced_motion(void) {
    @autoreleasepool {
        if (![NSThread isMainThread]) return -1;
        if (@available(macOS 10.12, *)) {
            return [[NSWorkspace sharedWorkspace] accessibilityDisplayShouldReduceMotion] ? 1 : 0;
        }
        return -1;
    }
}

// Takes ownership of source. Only JPEG data reaches ImageIO's thumbnail decoder.
static bool draw_jpeg(CGImageSourceRef source, bool transform, uint8_t *rgba, size_t edge, size_t *size) {
    NSDictionary *options = @{
        (__bridge NSString *)kCGImageSourceShouldCache: @NO,
        (__bridge NSString *)kCGImageSourceCreateThumbnailFromImageAlways: @YES,
        (__bridge NSString *)kCGImageSourceCreateThumbnailWithTransform: @(transform),
        (__bridge NSString *)kCGImageSourceThumbnailMaxPixelSize: @(edge)
    };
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

bool nk_jpeg_thumbnail(const char *path, uint8_t *rgba, size_t edge, size_t *size) {
    @autoreleasepool {
        NSURL *url = [NSURL fileURLWithFileSystemRepresentation:path isDirectory:NO relativeToURL:nil];
        return draw_jpeg(CGImageSourceCreateWithURL((__bridge CFURLRef)url, NULL), true, rgba, edge, size);
    }
}

bool nk_embedded(const uint8_t *data, size_t len, uint8_t *rgba, size_t edge, size_t *size) {
    @autoreleasepool {
        CFDataRef bytes = CFDataCreateWithBytesNoCopy(NULL, data, len, kCFAllocatorNull);
        if (!bytes) return false;
        CGImageSourceRef source = CGImageSourceCreateWithData(bytes, NULL);
        bool ok = draw_jpeg(source, false, rgba, edge, size);
        CFRelease(bytes);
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

// Handle photo commands before the generic key handler turns Cmd+Shift+V
// into a text paste (and drops it entirely if the system clipboard is empty).
@interface NKPhotoMenu : NSObject <NSMenuItemValidation>
@property(nonatomic, weak) NSWindow *root;
@property(nonatomic) BOOL canCopy, canPaste;
@property(nonatomic) uint8_t pending;
@end
@implementation NKPhotoMenu
- (BOOL)validateMenuItem:(NSMenuItem *)item {
    return self.root && NSApp.keyWindow == self.root && !self.root.attachedSheet &&
           (item.tag == 1 ? self.canCopy : self.canPaste);
}
- (void)adjustments:(NSMenuItem *)item {
    self.pending |= (uint8_t)item.tag;
    self.root.contentView.needsDisplay = YES;
}
@end

uint8_t nk_photo_menu(const char *title, bool copy, bool paste) {
    if (!NSThread.isMainThread) return 0;
    static NKPhotoMenu *handler;
    if (!handler) {
        NSMenu *bar = NSApp.mainMenu;
        if (!bar || !bar.numberOfItems) return 0;
        NSString *name = [NSString stringWithUTF8String:title];
        for (NSWindow *window in NSApp.windows) {
            if (![window.title isEqualToString:name]) continue;
            handler = [NKPhotoMenu new];
            handler.root = window;
            // Cmd+Q must go through the same close checks as the red button.
            for (NSMenuItem *item in [bar itemAtIndex:0].submenu.itemArray) {
                if (item.action == @selector(terminate:)) {
                    item.target = window;
                    item.action = @selector(performClose:);
                }
            }
            NSMenu *menu = [[NSMenu alloc] initWithTitle:@"照片"];
            [bar addItemWithTitle:menu.title action:NULL keyEquivalent:@""].submenu = menu;
            for (int i=0;i<2;++i) {
                NSMenuItem *item = [menu addItemWithTitle:i ? @"粘贴调整" : @"复制调整"
                                                 action:@selector(adjustments:)
                                          keyEquivalent:i ? @"v" : @"c"];
                item.target = handler;
                item.keyEquivalentModifierMask = NSEventModifierFlagCommand | NSEventModifierFlagShift;
                item.tag = i+1;
            }
            [menu addItem:NSMenuItem.separatorItem];
            [menu addItemWithTitle:@"关闭窗口" action:@selector(performClose:) keyEquivalent:@"w"];
            break;
        }
    }
    handler.canCopy = copy;
    handler.canPaste = paste;
    uint8_t actions = handler.pending;
    handler.pending = 0;
    return actions;
}

#import <CoreImage/CoreImage.h>
#import <CoreImage/CIRAWFilter.h>

bool nk_raw_available(void) {
    if (@available(macOS 12.0, *)) return true;
    return false;
}

// Hold the lazy image graph until Rust has allocated the exact destination.
void *nk_raw_open(const char *path, uint32_t edge, size_t *size) {
    @autoreleasepool {
        if (@available(macOS 12.0, *)) {
            NSURL *url = [NSURL fileURLWithFileSystemRepresentation:path isDirectory:NO relativeToURL:nil];
            CIRAWFilter *raw = [CIRAWFilter filterWithImageURL:url];
            if (!raw) return NULL;
            CGFloat side = MAX(raw.nativeSize.width, raw.nativeSize.height);
            if (!(side > 0 && side <= 32768)) return NULL;
            raw.draftModeEnabled = NO;
            if (edge && edge < side) raw.scaleFactor = edge / side;
            CIImage *image = raw.outputImage;
            if (!image) return NULL;
            CGRect bounds = image.extent;
            CGFloat w = bounds.size.width, h = bounds.size.height;
            if (!(w >= 1 && h >= 1 && w * h <= 100000000 && w <= 32768 && h <= 32768)) return NULL;
            size[0] = (size_t)w;
            size[1] = (size_t)h;
            return (__bridge_retained void *)image;
        }
        return NULL;
    }
}

bool nk_raw_render(void *handle, uint16_t *rgba, size_t length) {
    @autoreleasepool {
        CIImage *image = (__bridge_transfer CIImage *)handle;
        if (!rgba) return false;
        size_t w = (size_t)image.extent.size.width, h = (size_t)image.extent.size.height;
        if (length != w * h * 4) return false;
        static CIContext *context;
        static dispatch_once_t once;
        dispatch_once(&once, ^{
            context = [CIContext contextWithOptions:@{ kCIContextCacheIntermediates: @NO }];
        });
        CIRenderDestination *dst = [[CIRenderDestination alloc] initWithBitmapData:rgba
            width:w height:h bytesPerRow:w*8 format:kCIFormatRGBA16];
        if (!dst) return false;
        CGColorSpaceRef srgb = CGColorSpaceCreateWithName(kCGColorSpaceSRGB);
        if (!srgb) return false;
        dst.colorSpace = srgb;
        CGColorSpaceRelease(srgb);
        dst.flipped = YES;
        CIRenderTask *task = [context startTaskToRender:image fromRect:image.extent
                                          toDestination:dst atPoint:CGPointZero error:NULL];
        return [task waitUntilCompletedAndReturnError:NULL] != nil;
    }
}

#import <Accelerate/Accelerate.h>

// Treat tightly packed data as one row. Identical row strides permit
// in-place conversion, with no extra 270 MB destination for a 45 MP photo.
bool nk_pack_rgb16(uint16_t *rgba, size_t pixels) {
    vImage_Buffer row = {rgba, 1, pixels, pixels * 8};
    return vImageConvert_RGBA16UtoRGB16U(&row, &row, kvImageDoNotTile) == kvImageNoError;
}

bool nk_rotate_rgba(const uint8_t *src, uint8_t *dst, size_t w, size_t h, bool clockwise) {
    vImage_Buffer input = {(void *)src, h, w, w*4};
    vImage_Buffer output = {dst, w, h, h*4};
    const Pixel_8888 clear = {0, 0, 0, 0};
    uint8_t turn = clockwise ? kRotate90DegreesClockwise : kRotate90DegreesCounterClockwise;
    return vImageRotate90_ARGB8888(&input, &output, turn, clear, kvImageNoFlags) == kvImageNoError;
}
