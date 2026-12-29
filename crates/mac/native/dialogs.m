// Windows that ask something before a game starts.
#import <Cocoa/Cocoa.h>
#import "dialogs.h"

static void getReady(void) {
    [NSApplication sharedApplication];
    [NSApp setActivationPolicy:NSApplicationActivationPolicyRegular];
    [NSApp activate];
}

int dialog_ask(const char *title, const char *text, const char *document, const char *buttons) {
    @autoreleasepool {
        getReady();
        NSAlert *alert = [NSAlert new];
        alert.messageText = @(title);
        alert.informativeText = @(text);
        for (NSString *name in [@(buttons) componentsSeparatedByString:@"\n"]) [alert addButtonWithTitle:name];
        if (*document) {
            NSScrollView *scroll = [NSTextView scrollableTextView];
            scroll.frame = NSMakeRect(0, 0, 560, 320);
            NSTextView *view = scroll.documentView;
            view.string = @(document);
            view.editable = NO;
            alert.accessoryView = scroll;
        }
        return (int)([alert runModal] - NSAlertFirstButtonReturn);
    }
}

int dialog_file(const char *text, char *path, size_t most) {
    @autoreleasepool {
        getReady();
        NSOpenPanel *panel = [NSOpenPanel openPanel];
        panel.message = @(text);
        if ([panel runModal] != NSModalResponseOK) return 0;
        return [panel.URL getFileSystemRepresentation:path maxLength:most];
    }
}

void dialog_wait(const char *text, int (*is_done)(void *), void *context) {
    @autoreleasepool {
        // Most of the time everything is there already.
        for (int i = 0; i < 30; i++) {
            if (is_done(context)) return;
            [NSThread sleepForTimeInterval:0.01];
        }
        getReady();
        NSWindow *window = [[NSWindow alloc] initWithContentRect:NSMakeRect(0, 0, 420, 90)
            styleMask:NSWindowStyleMaskTitled backing:NSBackingStoreBuffered defer:NO];
        window.releasedWhenClosed = NO;
        NSTextField *label = [NSTextField labelWithString:@(text)];
        label.frame = NSMakeRect(20, 50, 380, 20);
        NSProgressIndicator *bar = [[NSProgressIndicator alloc] initWithFrame:NSMakeRect(20, 20, 380, 20)];
        bar.indeterminate = YES;
        [window.contentView addSubview:label];
        [window.contentView addSubview:bar];
        [bar startAnimation:nil];
        [window center];
        NSModalSession session = [NSApp beginModalSessionForWindow:window];
        while (!is_done(context)) {
            [NSApp runModalSession:session];
            [NSRunLoop.currentRunLoop runMode:NSModalPanelRunLoopMode beforeDate:[NSDate dateWithTimeIntervalSinceNow:0.05]];
        }
        [NSApp endModalSession:session];
        [window close];
    }
}
