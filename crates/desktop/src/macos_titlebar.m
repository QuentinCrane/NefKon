#import <AppKit/AppKit.h>

// Synchronous main-thread bridge. Keep in sync with WindowState in macos.rs.
typedef struct {
    uint8_t studio, toolbar, menus, focus, enabled, selected, paste, edited;
    uint8_t page, left, right, browserDocked, inspectorDocked, undo, redo, rotate;
    uint8_t hidden, file;
    size_t count;
} NKWindowState;

@interface NKWorkspace : NSObject <NSToolbarDelegate, NSMenuItemValidation>
@property(nonatomic, weak) NSWindow *root;
@property(nonatomic, copy) NSString *originalTitle;
@property(nonatomic) NKWindowState state;
@property(nonatomic, strong) NSMutableArray<NSString *> *pending;
@property(nonatomic, strong) NSToolbar *bar;
@property(nonatomic, copy) NSArray<NSString *> *items;
@property(nonatomic, copy) NSDictionary<NSString *, NSArray<NSString *> *> *tools;
@end
static NKWorkspace *workspace;

// App-local policy, before winit creates its very first window. Setting
// tabbingMode after creation is too late inside a fullscreen workspace:
// AppKit can already have merged the new preference window into a tab.
void nk_disable_automatic_window_tabbing(void) {
    if (NSThread.isMainThread) NSWindow.allowsAutomaticWindowTabbing = NO;
}

// Status, document editing history, count labels and menu checkmarks are
// independent of the native toolbar. Updating them must not invalidate the
// NSView hierarchy or rewrite all toolbar item state during a slider gesture.
bool nk_toolbar_requires_update(const NKWindowState *a, const NKWindowState *b) {
    return a->studio != b->studio || a->toolbar != b->toolbar ||
        a->focus != b->focus || a->enabled != b->enabled ||
        a->selected != b->selected || a->page != b->page ||
        a->browserDocked != b->browserDocked || a->inspectorDocked != b->inspectorDocked ||
        a->hidden != b->hidden || (a->count == 0) != (b->count == 0);
}

// The monitor manager uses the stable creation title even when the visible
// name changes. Never redirect operations on a detached panel to the main one.
NSWindow *nk_workspace_for_title(NSString *title) {
    return [workspace.originalTitle isEqualToString:title] ? workspace.root : nil;
}

// winit owns the window and its close delegate. Keep only a weak reference so
// reopening settings can bind a new window without retaining its renderer.
@interface NKSettings : NSObject <NSToolbarDelegate>
@property(nonatomic, weak) NSWindow *window;
@property(nonatomic, copy) NSArray<NSString *> *pages;
@property(nonatomic, copy) NSArray<NSString *> *symbols;
@property(nonatomic) NSInteger pendingPage;
@property(nonatomic) BOOL pendingSave;
@end
static NKSettings *settings;

@implementation NKSettings
- (NSArray *)toolbarDefaultItemIdentifiers:(NSToolbar *)bar { return self.pages; }
- (NSArray *)toolbarAllowedItemIdentifiers:(NSToolbar *)bar { return self.pages; }
- (NSArray *)toolbarSelectableItemIdentifiers:(NSToolbar *)bar { return self.pages; }
- (NSToolbarItem *)toolbar:(NSToolbar *)bar itemForItemIdentifier:(NSString *)key
       willBeInsertedIntoToolbar:(BOOL)insert {
    NSUInteger i = [self.pages indexOfObject:key];
    if (i == NSNotFound) return nil;
    NSToolbarItem *item = [[NSToolbarItem alloc] initWithItemIdentifier:key];
    item.label = key;
    item.target = self;
    item.action = @selector(selectPage:);
    if (@available(macOS 11.0,*))
        item.image = [NSImage imageWithSystemSymbolName:self.symbols[i] accessibilityDescription:key];
    return item;
}
- (void)selectPage:(NSToolbarItem *)sender {
    self.pendingPage = [self.pages indexOfObject:sender.itemIdentifier];
    self.window.contentView.needsDisplay = YES;
}
- (instancetype)initWithWindow:(NSWindow *)window {
    if ((self=[super init])) {
        self.window = window;
        self.pages = @[@"界面与辅助功能", @"工作区", @"照片查看", @"处理与元数据"];
        self.symbols = @[@"paintbrush", @"rectangle.split.3x1", @"photo", @"slider.horizontal.3"];
        self.pendingPage = NSNotFound;
        window.appearance = [NSAppearance appearanceNamed:NSAppearanceNameDarkAqua];
        // This is a separate regular window, never an attached child/sheet.
        // Do not let a fullscreen photo or its workspace titlebar own it.
        if (window.parentWindow) [window.parentWindow removeChildWindow:window];
        window.level = NSNormalWindowLevel;
        window.hidesOnDeactivate = NO;
        window.excludedFromWindowsMenu = NO;
        window.tabbingMode = NSWindowTabbingModeDisallowed;
        window.tabbingIdentifier = @"NefKon.Settings";
        window.collectionBehavior = (window.collectionBehavior & ~(NSWindowCollectionBehaviorFullScreenPrimary |
            NSWindowCollectionBehaviorFullScreenNone | NSWindowCollectionBehaviorCanJoinAllSpaces)) |
            NSWindowCollectionBehaviorFullScreenAuxiliary | NSWindowCollectionBehaviorMoveToActiveSpace;
        if (@available(macOS 11.0,*)) window.toolbarStyle = NSWindowToolbarStylePreference;
        NSToolbar *bar = [[NSToolbar alloc] initWithIdentifier:@"NefKonSettings"];
        bar.displayMode = NSToolbarDisplayModeIconAndLabel;
        bar.delegate = self;
        window.toolbar = bar;
        NSScreen *screen = workspace.root.screen ?: window.screen;
        if (screen) {
            NSRect area = screen.visibleFrame;
            NSRect frame = window.frame;
            frame.size.width = MIN(frame.size.width, area.size.width);
            frame.size.height = MIN(frame.size.height, area.size.height);
            frame.origin = NSMakePoint(round(NSMidX(area) - NSWidth(frame)/2),
                                       round(NSMidY(area) - NSHeight(frame)/2));
            [window setFrame:frame display:NO];
        }
    }
    return self;
}
@end

// eframe connects AccessKit to the root window only. Keep its accessible
// settings dialog when a user relies on VoiceOver or Switch Control.
bool nk_separate_settings(void) {
    if (!NSThread.isMainThread) return false;
    NSWorkspace *system = NSWorkspace.sharedWorkspace;
    return !system.voiceOverEnabled && !system.switchControlEnabled;
}

// No window enumeration, toolbar rebuild or redraw during steady-state use.
uint8_t nk_settings_page(uint8_t current, bool *save) {
    if (!NSThread.isMainThread) return UINT8_MAX;
    if (!settings.window || !settings.window.visible) {
        for (NSWindow *w in NSApp.windows) {
            if (w != workspace.root && [w.title isEqual:@"NefKon 设置"] &&
                (w.visible || w == NSApp.keyWindow)) {
                if (settings.window != w) settings = [[NKSettings alloc] initWithWindow:w];
                break;
            }
        }
    }
    if (!settings.window || current >= settings.pages.count) return UINT8_MAX;
    if (settings.pendingPage != NSNotFound) {
        current = settings.pendingPage;
        settings.pendingPage = NSNotFound;
    }
    if (settings.pendingSave) {
        *save = true;
        settings.pendingSave = NO;
    }
    NSToolbar *bar = settings.window.toolbar;
    NSString *key = settings.pages[current];
    if (![bar.selectedItemIdentifier isEqual:key]) bar.selectedItemIdentifier = key;
    return current;
}

@implementation NKWorkspace
- (BOOL)allowed:(NSString *)command {
    NKWindowState s = self.state;
    // Explicit chrome control has no text-edit/slider shortcut ambiguity.
    if ([command isEqual:@"toolbar"]) return s.studio && !s.focus && !self.root.attachedSheet;
    if ([command isEqual:@"settings"]) return self.root && !self.root.attachedSheet;
    if ([command isEqual:@"closeWindow"]) return NSApp.keyWindow && !NSApp.keyWindow.attachedSheet;
    if (!s.enabled || s.focus || self.root.attachedSheet) return NO;
    if ([command isEqual:@"rotate"]) return s.rotate;
    if ([command isEqual:@"customize"]) return s.studio && self.bar.isVisible;
    if ([command isEqual:@"fit"] || [command isEqual:@"actual"]) return s.selected && s.page != 0;
    if ([command isEqual:@"paste"]) return s.paste;
    if ([command isEqual:@"undo"]) return s.undo;
    if ([command isEqual:@"redo"]) return s.redo;
    if ([command isEqual:@"left"]) return s.browserDocked;
    if ([command isEqual:@"right"]) return s.inspectorDocked;
    if ([command isEqual:@"slides"] || [command isEqual:@"all"]) return s.count != 0;
    if ([command isEqual:@"menus"]) return s.studio;
    if ([command isEqual:@"save"]) return s.selected || s.edited;
    if ([command isEqual:@"copy"] || [command isEqual:@"print"] ||
        [command isEqual:@"export"] || [command isEqual:@"external"] ||
        [command isEqual:@"adjust"]) return s.selected;
    return YES;
}
- (BOOL)validateMenuItem:(NSMenuItem *)item {
    NSString *key = item.representedObject;
    NKWindowState s = self.state;
    BOOL inSettings = settings.window && NSApp.keyWindow == settings.window;
    if ([key isEqual:@"settings"]) return [self allowed:key];
    if ([key isEqual:@"closeWindow"]) return [self allowed:key];
    if ([key isEqual:@"save"]) {
        item.title = inSettings ? @"保存设置" : @"保存调整";
        if (inSettings) return !settings.window.attachedSheet;
    }
    if ([key isEqual:@"left"]) item.state = s.left;
    if ([key isEqual:@"right"]) item.state = s.right;
    if ([key isEqual:@"menus"]) item.state = s.menus;
    if ([key isEqual:@"toolbar"]) {
        item.state = s.toolbar;
        item.title = s.toolbar ? @"收起工具栏" : @"展开工具栏";
    }
    NSUInteger idx = [@[@"grid",@"single",@"compare"] indexOfObject:key];
    if (idx != NSNotFound) item.state = idx == s.page;
    return self.root && NSApp.keyWindow == self.root && [self allowed:key];
}
- (void)send:(NSString *)command {
    if (!command || !self.root || ![self allowed:command]) return;
    [self.pending addObject:command];
    self.root.contentView.needsDisplay = YES;
}
- (void)menuAction:(NSMenuItem *)sender {
    if ([sender.representedObject isEqual:@"settings"] && settings.window.visible) {
        if (settings.window.miniaturized) [settings.window deminiaturize:nil];
        [settings.window makeKeyAndOrderFront:nil];
    } else if ([sender.representedObject isEqual:@"closeWindow"]) {
        NSWindow *active = NSApp.keyWindow;
        if (active && !active.attachedSheet) [active performClose:nil];
    } else if ([sender.representedObject isEqual:@"save"] && settings.window && NSApp.keyWindow == settings.window) {
        settings.pendingSave = YES;
        settings.window.contentView.needsDisplay = YES;
    } else if ([sender.representedObject isEqual:@"customize"]) [self.bar runCustomizationPalette:sender];
    else [self send:sender.representedObject];
}
- (void)toolAction:(NSToolbarItem *)sender { [self send:sender.itemIdentifier]; }
- (void)pageAction:(NSSegmentedControl *)sender {
    NSInteger i = sender.selectedSegment;
    if (i >= 0 && i < 3) [self send:@[@"grid",@"single",@"compare"][i]];
}
- (void)exitedFullScreen:(NSNotification *)note {
    if (self.state.focus) {
        [self.pending addObject:@"exitFocus"];
        self.root.contentView.needsDisplay = YES;
    }
}
- (NSMenuItem *)command:(NSString *)key title:(NSString *)title shortcut:(NSString *)shortcut {
    NSMenuItem *item = [[NSMenuItem alloc] initWithTitle:title action:@selector(menuAction:)
                                         keyEquivalent:shortcut.lowercaseString];
    item.target = self;
    item.representedObject = key;
    if (![shortcut isEqual:shortcut.lowercaseString])
        item.keyEquivalentModifierMask = NSEventModifierFlagCommand | NSEventModifierFlagShift;
    return item;
}
- (NSMenu *)menu:(NSString *)title entries:(NSArray *)entries {
    NSMenu *menu = [[NSMenu alloc] initWithTitle:title];
    [NSApp.mainMenu addItemWithTitle:title action:NULL keyEquivalent:@""].submenu = menu;
    for (NSArray *e in entries) {
        if (e.count == 0) [menu addItem:NSMenuItem.separatorItem];
        else [menu addItem:[self command:e[0] title:e[1] shortcut:e[2]]];
    }
    return menu;
}
- (void)installMenus {
    NSMenu *app = [NSApp.mainMenu itemAtIndex:0].submenu;
    [NSApp.mainMenu itemAtIndex:0].title = @"NefKon";
    app.title = @"NefKon";
    for (NSMenuItem *item in app.itemArray) {
        if (item.action == @selector(terminate:)) {
            item.target = self.root;
            item.action = @selector(performClose:);
        }
    }
    [app insertItem:[self command:@"settings" title:@"设置…" shortcut:@","] atIndex:MIN(2,app.numberOfItems)];
    [app insertItem:NSMenuItem.separatorItem atIndex:MIN(3,app.numberOfItems)];
    NSMenu *file = [self menu:@"文件" entries:@[
        @[@"open",@"打开文件夹…",@"o"], @[@"path",@"打开路径…",@"l"], @[@"import",@"导入照片…",@""], @[],
        @[@"save",@"保存调整",@"s"], @[@"export",@"导出…",@"e"], @[@"batchExport",@"批量导出…",@""], @[@"print",@"打印…",@"p"], @[]]];
    [file addItem:[self command:@"closeWindow" title:@"关闭窗口" shortcut:@"w"]];
    [self menu:@"编辑" entries:@[
        @[@"undo",@"撤销调整",@"z"], @[@"redo",@"重做调整",@"Z"], @[],
        @[@"all",@"全选照片",@"a"], @[@"copy",@"复制调整",@"C"], @[@"paste",@"粘贴调整",@"V"], @[@"settings",@"选项…",@"k"]]];
    [self menu:@"照片" entries:@[
        @[@"rotate",@"顺时针旋转 90°",@"r"], @[@"adjust",@"打开调整面板",@""],
        @[@"external",@"用其他应用打开…",@""], @[@"slides",@"幻灯片…",@""], @[@"video",@"视频信息…",@""]]];
    NSMenu *view = [self menu:@"显示" entries:@[
        @[@"grid",@"图库",@"1"], @[@"single",@"单图",@"2"], @[@"compare",@"对比",@"3"], @[],
        @[@"list",@"列表",@""], @[@"four",@"四图选片",@""], @[@"beforeAfter",@"前后对比",@""], @[],
        @[@"fit",@"适合窗口",@""], @[@"actual",@"原尺寸",@""], @[],
        @[@"scaleUp",@"放大界面",@"+"], @[@"scaleDown",@"缩小界面",@"-"], @[@"scaleReset",@"界面恢复到 100%",@""], @[],
        @[@"left",@"浏览器侧栏",@""], @[@"right",@"检查器",@""],
        @[@"toolbar",@"显示工具栏",@""], @[@"customize",@"自定义工具栏…",@""], @[@"menus",@"显示完整菜单栏",@""], @[]]];
    for (NSMenuItem *item in view.itemArray) {
        // Command+0…5 already rates a photo.
        if ([@[@"grid",@"single",@"compare"] containsObject:item.representedObject])
            item.keyEquivalentModifierMask = NSEventModifierFlagCommand | NSEventModifierFlagOption;
        if ([item.representedObject isEqual:@"toolbar"]) {
            item.keyEquivalent = @"t";
            item.keyEquivalentModifierMask = NSEventModifierFlagCommand | NSEventModifierFlagOption;
        } else if ([item.representedObject isEqual:@"scaleReset"]) {
            item.keyEquivalent = @"0";
            item.keyEquivalentModifierMask = NSEventModifierFlagCommand | NSEventModifierFlagShift;
        }
    }
    NSMenuItem *full = [view addItemWithTitle:@"进入全屏幕" action:@selector(toggleFullScreen:) keyEquivalent:@"f"];
    full.keyEquivalentModifierMask = NSEventModifierFlagCommand | NSEventModifierFlagControl;
    NSMenu *windows = [self menu:@"窗口" entries:@[]];
    [windows addItemWithTitle:@"最小化" action:@selector(performMiniaturize:) keyEquivalent:@"m"];
    [windows addItemWithTitle:@"缩放" action:@selector(performZoom:) keyEquivalent:@""];
    NSApp.windowsMenu = windows;
}
- (void)layoutPages:(NSSegmentedControl *)pages {
    BOOL compact = NSWidth(self.root.contentView.bounds) < 900.;
    NSArray *labels = @[@"图库",@"单图",@"对比"];
    CGFloat targetWidth = compact ? 40. : 72.;
    if ([pages widthForSegment:0] == targetWidth) return;
    for (NSInteger i=0;i<3;i++) {
        NSString *label = compact ? @"" : labels[i];
        if (![[pages labelForSegment:i] isEqualToString:label])
            [pages setLabel:label forSegment:i];
        [pages setWidth:targetWidth forSegment:i];
        [pages setToolTip:labels[i] forSegment:i];
    }
    [pages sizeToFit];
    [pages invalidateIntrinsicContentSize];
}
- (void)resizedWorkspace:(NSNotification *)note {
    for (NSToolbarItem *item in self.bar.items)
        if ([item.itemIdentifier isEqual:@"pages"])
            [self layoutPages:(NSSegmentedControl *)item.view];
}
- (NSArray *)toolbarDefaultItemIdentifiers:(NSToolbar *)bar { return self.items; }
- (NSArray *)toolbarAllowedItemIdentifiers:(NSToolbar *)bar {
    return @[@"left",@"open",@"import",@"video",@"pages",@"external",@"slides",@"print",
             @"export",@"menus",@"right",@"toolbar",NSToolbarSpaceItemIdentifier,NSToolbarFlexibleSpaceItemIdentifier];
}
- (NSToolbarItem *)toolbar:(NSToolbar *)toolbar itemForItemIdentifier:(NSString *)key
       willBeInsertedIntoToolbar:(BOOL)insert {
    NSToolbarItem *item = [[NSToolbarItem alloc] initWithItemIdentifier:key];
    item.autovalidates = NO;
    if ([key isEqual:@"pages"]) {
        NSSegmentedControl *pages = [NSSegmentedControl segmentedControlWithLabels:@[@"图库",@"单图",@"对比"]
                         trackingMode:NSSegmentSwitchTrackingSelectOne target:self action:@selector(pageAction:)];
        pages.segmentStyle = NSSegmentStyleAutomatic;
        pages.controlSize = NSControlSizeRegular;
        pages.font = [NSFont systemFontOfSize:13.0];
        [pages setAccessibilityLabel:@"工作区"];
        NSArray *symbols = @[@"square.grid.2x2", @"photo", @"rectangle.split.2x1"];
        NSArray *labels = @[@"图库",@"单图",@"对比"];
        for (NSInteger i=0;i<3;i++) {
            if (@available(macOS 11.0,*)) {
                [pages setImage:[NSImage imageWithSystemSymbolName:symbols[i] accessibilityDescription:labels[i]]
                     forSegment:i];
                [pages setImageScaling:NSImageScaleProportionallyDown forSegment:i];
            }
        }
        [self layoutPages:pages];
        item.label = @"工作区";
        pages.selectedSegment = self.state.page;
        pages.enabled = self.state.enabled && !self.state.focus;
        item.view = pages;
        item.visibilityPriority = NSToolbarItemVisibilityPriorityHigh;
    } else {
        NSArray *spec = self.tools[key];
        if (!spec) return nil;
        item.label = spec[0];
        item.toolTip = spec[0];
        if (@available(macOS 11.0,*)) {
            item.image = [NSImage imageWithSystemSymbolName:spec[1] accessibilityDescription:spec[0]];
            if (!item.image) item.image = [NSImage imageWithSystemSymbolName:@"ellipsis.circle" accessibilityDescription:spec[0]];
        }
        item.target = self;
        item.action = @selector(toolAction:);
        item.enabled = [self allowed:key];
        if ([key isEqual:@"menus"] || [key isEqual:@"export"] || [key isEqual:@"toolbar"])
            item.visibilityPriority = NSToolbarItemVisibilityPriorityHigh;
    }
    return item;
}
- (void)updateToolbar:(NKWindowState)s previous:(NKWindowState)previous {
    if (@available(macOS 11.0,*)) {
        if (!s.studio) {
            if (self.bar) self.root.toolbar = nil;
            self.bar = nil;
            return;
        }
        if (!self.bar || previous.hidden != s.hidden) {
            NSMutableArray *items = [NSMutableArray arrayWithObjects:@"left",@"open",nil];
            if (!(s.hidden & 1)) [items addObject:@"import"];
            [items addObjectsFromArray:@[NSToolbarFlexibleSpaceItemIdentifier,@"pages",NSToolbarFlexibleSpaceItemIdentifier]];
            if (!(s.hidden & 32)) [items addObject:@"export"];
            [items addObjectsFromArray:@[@"menus",@"right",@"toolbar"]];
            self.items = items;
            self.bar = [[NSToolbar alloc] initWithIdentifier:@"NefKonWorkspace"];
            self.bar.allowsUserCustomization = YES;
            self.bar.displayMode = NSToolbarDisplayModeIconOnly;
            self.bar.autosavesConfiguration = YES;
            self.bar.delegate = self;
            self.bar.centeredItemIdentifier = @"pages";
            self.root.toolbarStyle = NSWindowToolbarStyleUnified;
            self.root.toolbar = self.bar;
        }
        BOOL visible = s.toolbar && !s.focus;
        if (self.bar.visible != visible) self.bar.visible = visible;
        for (NSToolbarItem *item in self.bar.items) {
            if ([item.itemIdentifier isEqual:@"pages"]) {
                NSSegmentedControl *pages = (NSSegmentedControl *)item.view;
                if (pages.selectedSegment != s.page) pages.selectedSegment = s.page;
                BOOL enabled = s.enabled && !s.focus;
                if (pages.enabled != enabled) pages.enabled = enabled;
            } else if (self.tools[item.itemIdentifier]) {
                BOOL enabled = [self allowed:item.itemIdentifier];
                if (item.enabled != enabled) item.enabled = enabled;
            }
        }
    }
}
- (instancetype)initWithWindow:(NSWindow *)window {
    if ((self=[super init])) {
        self.root = window;
        self.originalTitle = window.title;
        self.pending = [NSMutableArray array];
        self.tools = @{
            @"left":@[@"浏览器侧栏",@"sidebar.left"], @"open":@[@"打开文件夹",@"folder"],
            @"import":@[@"导入",@"square.and.arrow.down"], @"video":@[@"视频信息",@"film"],
            @"external":@[@"其他应用",@"arrow.up.forward.app"], @"slides":@[@"幻灯片",@"play.rectangle"],
            @"print":@[@"打印",@"printer"], @"export":@[@"导出",@"square.and.arrow.up"],
            @"menus":@[@"完整菜单栏",@"ellipsis.circle"], @"right":@[@"检查器",@"sidebar.right"], @"toolbar":@[@"收起工具栏",@"chevron.up.square"]};
        window.appearance = [NSAppearance appearanceNamed:NSAppearanceNameDarkAqua];
        window.titleVisibility = NSWindowTitleVisible;
        window.tabbingMode = NSWindowTabbingModeDisallowed;
        window.tabbingIdentifier = @"NefKon.Workspace";
        window.movableByWindowBackground = NO;
        [NSNotificationCenter.defaultCenter addObserver:self selector:@selector(resizedWorkspace:)
            name:NSWindowDidResizeNotification object:window];
        [NSNotificationCenter.defaultCenter addObserver:self selector:@selector(exitedFullScreen:)
            name:NSWindowDidExitFullScreenNotification object:window];
        [self installMenus];
    }
    return self;
}
@end

void nk_customize_toolbar(void) {
    if (NSThread.isMainThread && workspace.root && !workspace.root.attachedSheet && workspace.bar.isVisible) {
        [workspace.root makeKeyAndOrderFront:nil];
        [workspace.bar runCustomizationPalette:nil];
    }
}

// Update only on changed state. UTF-8 strings are borrowed for this call only.
bool nk_titlebar(const char *name, const NKWindowState *state, const char *path,
                 const char *status, char *action, size_t capacity) {
    if (!NSThread.isMainThread) return false;
    @autoreleasepool {
        if (!workspace) {
            if (!NSApp.mainMenu.numberOfItems) return false;
            NSString *title = [NSString stringWithUTF8String:name];
            for (NSWindow *w in NSApp.windows) {
                if ([w.title isEqual:title]) { workspace = [[NKWorkspace alloc] initWithWindow:w]; break; }
            }
        }
        NSWindow *window = workspace.root;
        if (!window) return false;
        if (state) {
            NKWindowState previous = workspace.state;
            workspace.state = *state;
            if (path) {
                NSString *file = [NSString stringWithUTF8String:path];
                window.representedURL = file.isAbsolutePath ? [NSURL fileURLWithPath:file isDirectory:!state->file] : nil;
                window.title = file.lastPathComponent.length ? file.lastPathComponent : @"NefKon";
            }
            if (@available(macOS 11.0,*)) {
                if (status || previous.count != state->count || path) {
                    NSString *text = status ? [NSString stringWithUTF8String:status] : nil;
                    NSString *caption = text.length ? text : [NSString stringWithFormat:@"NefKon · %zu 张照片",state->count];
                    if (![window.subtitle isEqualToString:caption]) window.subtitle = caption;
                }
            }
            if (window.documentEdited != state->edited) window.documentEdited = state->edited;
            if ((!workspace.bar && state->studio) || nk_toolbar_requires_update(&previous, state))
                [workspace updateToolbar:*state previous:previous];
        }
        if (workspace.pending.count) {
            [workspace.pending.firstObject getCString:action maxLength:capacity encoding:NSUTF8StringEncoding];
            [workspace.pending removeObjectAtIndex:0];
            if (workspace.pending.count) window.contentView.needsDisplay = YES;
        }
        return workspace.bar != nil;
    }
}
