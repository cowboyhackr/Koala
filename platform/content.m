#import <AppKit/AppKit.h>
#import <WebKit/WebKit.h>
#import <Speech/Speech.h>
#import <AVFoundation/AVFoundation.h>

// The window specification uses the outer frame. GPUI expects the content size.
double bb_content_height(double height) {
    NSWindowStyleMask style = NSWindowStyleMaskTitled | NSWindowStyleMaskClosable |
        NSWindowStyleMaskMiniaturizable | NSWindowStyleMaskResizable;
    NSRect content = [NSWindow contentRectForFrameRect:NSMakeRect(0, 0, 1180, height) styleMask:style];
    return NSHeight(content);
}

// Resolve a saved run's zone for each instant, including DST changes.
int32_t bb_run_zone(int64_t seconds, const char *identifier, char *output, size_t capacity) {
    @autoreleasepool {
        NSTimeZone *zone = [NSTimeZone timeZoneWithName:[NSString stringWithUTF8String:identifier]];
        NSDate *date = [NSDate dateWithTimeIntervalSince1970:seconds];
        NSString *name = [zone abbreviationForDate:date];
        if (![name getCString:output maxLength:capacity encoding:NSUTF8StringEncoding]) return INT32_MIN;
        return (int32_t)[zone secondsFromGMTForDate:date];
    }
}

void bb_zone(int64_t seconds, char *output, size_t capacity) {
    @autoreleasepool {
        NSDate *date = [NSDate dateWithTimeIntervalSince1970:seconds];
        NSString *name = [[NSTimeZone localTimeZone] abbreviationForDate:date];
        if (![name getCString:output maxLength:capacity encoding:NSUTF8StringEncoding] && capacity) output[0] = 0;
    }
}

// Each isolated view can resolve only its immutable, explicit resource map.
@interface BBAssets : NSObject <WKURLSchemeHandler>
@property(copy) NSDictionary *files;
@property(copy) NSString *host;
// Research documents have exact, query-sensitive addresses. Record misses
// for inspection only. A web process cannot ask the network for a resource.
@property(strong) NSMutableOrderedSet<NSString *> *missing;
@end
@implementation BBAssets
- (NSArray *)fileForRequest:(NSURLRequest *)request {
    NSURL *url=request.URL;
    if (![url.host isEqualToString:self.host] || url.user || url.password || url.port ||
        !([request.HTTPMethod isEqualToString:@"HEAD"] || [request.HTTPMethod isEqualToString:@"GET"])) return nil;
    NSString *name=url.path.length>1 ? [url.path substringFromIndex:1] : @"";
    if (self.missing) {
        if (![request.HTTPMethod isEqual:@"GET"] || request.HTTPBody || request.HTTPBodyStream) return nil;
        NSURLComponents *parts=[NSURLComponents componentsWithURL:url resolvingAgainstBaseURL:YES];
        name=parts.percentEncodedPath;
        if (!name.length || name.length>2048) return nil;
        if (parts.percentEncodedQuery) name=[name stringByAppendingFormat:@"?%@",parts.percentEncodedQuery];
        if (!self.files[name] && name.length<=2048 && self.missing.count<64)
            [self.missing addObject:name];
    }
    NSArray *pair=self.files[name];
    if (![pair isKindOfClass:NSArray.class] || pair.count!=2 ||
        ![pair[0] isKindOfClass:NSString.class] || ![pair[1] isKindOfClass:NSString.class]) return nil;
    return pair;
}
- (void)webView:(WKWebView *)view startURLSchemeTask:(id<WKURLSchemeTask>)task {
    (void)view;
    NSURLRequest *request=task.request;
    NSURL *url=request.URL;
    NSArray *pair=[self fileForRequest:request];
    BOOL head=[request.HTTPMethod isEqualToString:@"HEAD"];
    if (!pair) {
        [task didFailWithError:[NSError errorWithDomain:NSURLErrorDomain code:NSURLErrorResourceUnavailable userInfo:nil]];
        return;
    }
    NSData *bytes=[[NSData alloc] initWithBase64EncodedString:pair[1] options:0];
    if(!bytes) {
        [task didFailWithError:[NSError errorWithDomain:NSURLErrorDomain code:NSURLErrorCannotDecodeContentData userInfo:nil]];
        return;
    }
    NSDictionary *headers=@{@"Content-Type":pair[0],@"Cache-Control":@"no-store",
        @"X-Content-Type-Options":@"nosniff",@"Access-Control-Allow-Origin":@"*",
        @"Content-Length":@(bytes.length).stringValue,
        // The outer document's CSP does not apply after frame navigation.
        // Constrain every response, including HTML opened from a script.
        @"Content-Security-Policy":@"default-src 'none'; base-uri 'none'; form-action 'none'; "
         "connect-src blob: data: bb-asset: koala-preview:; img-src data: blob: bb-asset: koala-preview:; "
         "style-src 'unsafe-inline' bb-asset: koala-preview:; font-src data: bb-asset: koala-preview:; "
         "script-src 'unsafe-inline' bb-asset: koala-preview:; media-src bb-asset: koala-preview:; "
         "frame-src 'none'; worker-src 'none'; object-src 'none'"};
    [task didReceiveResponse:[[NSHTTPURLResponse alloc] initWithURL:url statusCode:200 HTTPVersion:@"HTTP/1.1" headerFields:headers]];
    if(!head) [task didReceiveData:bytes];
    [task didFinish];
}
- (void)webView:(WKWebView *)view stopURLSchemeTask:(id<WKURLSchemeTask>)task {
    (void)view; (void)task;
}
@end

// Saved pages keep an opaque origin and have no native bindings. Only
// the trusted outer document in a private world can hand local values to
// the host. A handler belongs to exactly one view, never to a URL.
@interface BBStorage : NSObject <WKScriptMessageHandler>
@property(copy) NSString *token;
@property(copy) NSURL *entry;
@property(copy) NSString *latest;
@property BOOL changed;
@end
@implementation BBStorage
- (void)userContentController:(WKUserContentController *)controller didReceiveScriptMessage:(WKScriptMessage *)message {
    (void)controller;
    if (!message.frameInfo.isMainFrame || ![message.body isKindOfClass:NSString.class]) return;
    NSString *raw = message.body;
    if (raw.length>1048576 || [raw isEqualToString:self.latest]) return;
    self.latest=raw;
    self.changed=YES;
}
@end
// The interactive HTTPS browser below uses an independent configuration.
@interface BBPage : WKWebView <WKNavigationDelegate>
@property BOOL failed;
@property(strong) BBStorage *storage;
@property(strong) BBAssets *documents;
@property(copy) NSString *researchEntry;
@end
@implementation BBPage
- (void)webView:(WKWebView *)view didFailProvisionalNavigation:(WKNavigation *)navigation withError:(NSError *)error {
    (void)view; (void)navigation;
    if (error.code != NSURLErrorCancelled) self.failed=YES;
}
- (void)webView:(WKWebView *)view didFailNavigation:(WKNavigation *)navigation withError:(NSError *)error {
    [self webView:view didFailProvisionalNavigation:navigation withError:error];
}
- (void)webViewWebContentProcessDidTerminate:(WKWebView *)view {
    (void)view; self.failed=YES;
}
- (void)webView:(WKWebView *)view decidePolicyForNavigationAction:(WKNavigationAction *)action decisionHandler:(void (^)(WKNavigationActionPolicy))reply {
    NSString *url = action.request.URL.absoluteString;
    NSString *entry=self.researchEntry ?: self.storage.entry.absoluteString ?: @"bb-asset://app/";
    BOOL local = ([url isEqualToString:entry] && action.targetFrame.isMainFrame && action.navigationType==WKNavigationTypeOther) || [url isEqualToString:@"about:blank"] || [url isEqualToString:@"about:srcdoc"] ||
                 [url hasPrefix:@"about:srcdoc#"] || [url hasPrefix:@"about:blank#"];
    if (!local && self.documents && action.targetFrame && !action.targetFrame.isMainFrame &&
        [action.request.URL.scheme isEqualToString:self.storage ? @"koala-preview" : @"bb-asset"] &&
        [action.request.HTTPMethod isEqualToString:@"GET"]) {
        NSArray *pair=[self.documents fileForRequest:action.request];
        local=[pair.firstObject isEqual:@"text/html"];
    }
    reply(local ? WKNavigationActionPolicyAllow : WKNavigationActionPolicyCancel);
}
@end
@interface BBMeasure : NSObject <WKScriptMessageHandler, WKScriptMessageHandlerWithReply>
@property (strong) NSArray *steps;
@property (strong) NSDictionary *state;
@property (strong) NSDictionary *report;
@property BOOL research;
@property BOOL interactive;
@property(copy) NSDictionary *bundle;
@property(strong) NSMutableOrderedSet<NSString *> *missing;
@property(strong) NSNumber *researchTop;
@property(copy) NSArray *researchFields;
@property(copy) NSArray<NSNumber *> *toggles;
@end
@implementation BBMeasure
// A disposable check process stores the cursor and fixture bytes only in memory.
- (void)userContentController:(WKUserContentController *)controller didReceiveScriptMessage:(WKScriptMessage *)message replyHandler:(void (^)(id, NSString *))reply {
    (void)controller;
    if (self.research && self.researchFields && !message.frameInfo.isMainFrame &&
        [message.name isEqualToString:@"researchFields"] && message.body == NSNull.null) {
        reply(self.researchFields,nil);
        return;
    }
    if (message.frameInfo.isMainFrame || !self.steps) { reply(nil,@"Invalid frame");return; }
    if (message.body == NSNull.null) {
        reply(@{@"steps":self.steps,@"state":self.state ?: @{}},nil);
        return;
    }
    NSDictionary *state=message.body;
    if (![state isKindOfClass:NSDictionary.class] || [state[@"index"] unsignedIntegerValue]>self.steps.count ||
        [state[@"index"] unsignedIntegerValue] <= [self.state[@"index"] unsignedIntegerValue] ||
        [NSJSONSerialization dataWithJSONObject:state options:0 error:nil].length>12582912) {
        reply(nil,@"Invalid reload state");return;
    }
    self.state=state;
    reply(@YES,nil);
}
- (void)userContentController:(WKUserContentController *)controller didReceiveScriptMessage:(WKScriptMessage *)message {
    (void)controller;
    if (!message.frameInfo.isMainFrame && [message.body isKindOfClass:NSDictionary.class])
        self.report = message.body;
}
@end
static BBPage *render(const char *source, BBMeasure *measure, NSRect frame, int width,const char *assets, BBStorage *saved) {
    WKWebViewConfiguration *config = [WKWebViewConfiguration new];
    config.websiteDataStore = WKWebsiteDataStore.nonPersistentDataStore;
    config.preferences.javaScriptCanOpenWindowsAutomatically = NO;
    config.mediaTypesRequiringUserActionForPlayback = WKAudiovisualMediaTypeAll;
    NSURL *base=saved.entry;
    BBAssets *documents=nil;
    NSURL *first=nil;
    BOOL hasFiles=assets && *assets && !measure.research;
    if (hasFiles) {
        NSDictionary *map=[NSJSONSerialization JSONObjectWithData:[[NSString stringWithUTF8String:assets] dataUsingEncoding:NSUTF8StringEncoding] options:0 error:nil];
        if (![map isKindOfClass:NSDictionary.class]) return nil;
        // Use addressable HTML only for a bundle containing other pages.
        // Keep an existing index.html intact when the entry has another name.
        for (id pair in map.allValues) {
            if ([pair isKindOfClass:NSArray.class] && [[pair firstObject] isEqual:@"text/html"]) {
                NSString *name=map[@""];
                if (name) {
                    if (![name isKindOfClass:NSString.class] || [name hasPrefix:@"."] ||
                        ![@[@"html",@"htm"] containsObject:name.pathExtension.lowercaseString] ||
                        [name rangeOfCharacterFromSet:[NSCharacterSet characterSetWithCharactersInString:@"/\\?#%"]].location!=NSNotFound ||
                        [name rangeOfCharacterFromSet:NSCharacterSet.controlCharacterSet].location!=NSNotFound ||
                        map[name]) return nil;
                } else {
                    name=@"index.html";
                    while (map[name]) name=[@"_" stringByAppendingString:name];
                }
                NSMutableDictionary *bundle=map.mutableCopy;
                [bundle removeObjectForKey:@""];
                NSData *initial=[NSData dataWithBytes:source length:strlen(source)];
                bundle[name]=@[@"text/html",[initial base64EncodedStringWithOptions:0]];
                map=bundle;
                NSURL *root=saved.entry.URLByDeletingLastPathComponent ?: [NSURL URLWithString:@"bb-asset://app/"];
                first=[root URLByAppendingPathComponent:name isDirectory:NO];
                if (!first) return nil;
                break;
            }
        }
        BBAssets *handler=[BBAssets new];
        handler.files=map;
        handler.host=@"app";
        [config setURLSchemeHandler:handler forURLScheme:@"bb-asset"];
        if (saved.entry) {
            // The outer page and relative resources use the same local origin.
            // The map is immutable, view-specific and contains no OS paths.
            BBAssets *previewFiles=[BBAssets new];
            previewFiles.files=map;
            previewFiles.host=saved.entry.host;
            [config setURLSchemeHandler:previewFiles forURLScheme:@"koala-preview"];
        } else {
            base=[NSURL URLWithString:@"bb-asset://app/"];
        }
        if (first) documents=saved.entry ? (BBAssets *)[config urlSchemeHandlerForURLScheme:@"koala-preview"] : handler;
    }
    if (measure.bundle) {
        BBAssets *handler=[BBAssets new];
        handler.files=measure.bundle[@"files"];
        handler.host=@"app";
        handler.missing=measure.missing=[NSMutableOrderedSet orderedSet];
        [config setURLSchemeHandler:handler forURLScheme:@"bb-asset"];
        base=[NSURL URLWithString:[@"bb-asset://app" stringByAppendingString:measure.bundle[@"base"]]];
        if (![base.host isEqualToString:@"app"] || base.user || base.password || base.port) return nil;
    }
    if (width==390 || width==1440) {
        NSString *script = [NSString stringWithFormat:@"(()=>{let frame=document.querySelector('iframe');let size=()=>{frame.style.width='%dpx';frame.style.height='%dpx';frame.style.transformOrigin='top left';frame.style.transform='scale('+Math.min(1,innerWidth/%d)+')';document.documentElement.style.overflowX='hidden'};size();addEventListener('resize',size)})()",width,width==390 ? 844 : 900,width];
        [config.userContentController addUserScript:[[WKUserScript alloc] initWithSource:script injectionTime:WKUserScriptInjectionTimeAtDocumentEnd forMainFrameOnly:YES inContentWorld:WKContentWorld.defaultClientWorld]];

    }
    if (!measure.research || measure.interactive) {
        NSString *storage =
#include "storage.inc"
        ;
        if (saved && !measure) {
            // Pass the initial JSON as a quoted string, never executable source.
            NSData *bytes=[NSJSONSerialization dataWithJSONObject:@[saved.latest] options:0 error:nil];
            NSString *seed=[[NSString alloc] initWithData:bytes encoding:NSUTF8StringEncoding];
            if(!seed) return nil;
            storage=[NSString stringWithFormat:
                @"(()=>{if(window===top||parent!==top||!(location.href.startsWith('about:srcdoc')||location.protocol==='koala-preview:'))return;"
                @"if(!window.name)window.name='bb-preview-v1:['+%@[0]+',[]]';"
                @"const bbSaveLocal=(value)=>parent.postMessage({bbLocal:value},'*');"
                @"%@\n})();",seed,storage];
            WKContentWorld *world=WKContentWorld.defaultClientWorld;
            NSString *listener=@"addEventListener('message',e=>{const frame=document.querySelector('iframe');"
                @"if(!frame||e.source!==frame.contentWindow||e.origin!=='null')return;"
                @"const raw=e.data?.bbLocal;if(typeof raw==='string'&&raw.length<=1048576)"
                @"window.webkit.messageHandlers.previewValues.postMessage(raw);});";
            [config.userContentController addScriptMessageHandler:saved contentWorld:world name:@"previewValues"];
            [config.userContentController addUserScript:[[WKUserScript alloc] initWithSource:listener injectionTime:WKUserScriptInjectionTimeAtDocumentStart forMainFrameOnly:YES inContentWorld:world]];
        }
        [config.userContentController addUserScript:[[WKUserScript alloc] initWithSource:storage injectionTime:WKUserScriptInjectionTimeAtDocumentStart forMainFrameOnly:NO inContentWorld:WKContentWorld.pageWorld]];
    }
    if (measure) {
        WKContentWorld *world = WKContentWorld.defaultClientWorld;
        NSString *script =
#include "measure.inc"
        ;
        if (measure.interactive) {
            if (@available(macOS 14.0, *)) config.preferences.inactiveSchedulingPolicy = WKInactiveSchedulingPolicyNone;
        }
        if (measure.steps) {
            // These disposable checks poll the DOM without a visible window.
            if (@available(macOS 14.0, *)) {
                config.preferences.inactiveSchedulingPolicy = WKInactiveSchedulingPolicyNone;
            }
            NSString *driver =
#include "checks.inc"
            ;
            script=[driver stringByAppendingString:script];
            [config.userContentController addScriptMessageHandlerWithReply:measure contentWorld:world name:@"browserSteps"];
        }
        if (measure.research) {
            script =
#include "research.inc"
            ;
            if (measure.interactive) {
                NSString *interaction =
#include "interactions.inc"
                ;
                script=[interaction stringByAppendingString:script];
            }
            // Only numeric DOM positions enter script source. The isolated world
            // receives field values as structured data through a private handler.
            if (measure.researchFields)
                [config.userContentController addScriptMessageHandlerWithReply:measure contentWorld:world name:@"researchFields"];
            NSString *steps=[measure.toggles componentsJoinedByString:@","];
            script=[[NSString stringWithFormat:@"const disclosureSteps=[%@];",steps] stringByAppendingString:script];
            if (measure.researchTop)
                script = [[NSString stringWithFormat:@"const viewportTop=%@;",measure.researchTop] stringByAppendingString:script];
        }
        [config.userContentController addScriptMessageHandler:measure contentWorld:world name:@"layoutReport"];
        [config.userContentController addUserScript:[[WKUserScript alloc] initWithSource:script
          injectionTime:WKUserScriptInjectionTimeAtDocumentEnd forMainFrameOnly:NO inContentWorld:world]];
    }
    BBPage *view = [[BBPage alloc] initWithFrame:frame configuration:config];
    if (measure.bundle) view.researchEntry=base.absoluteString;
    view.storage=saved;
    view.documents=documents;
    view.navigationDelegate = view;
    NSString *doc = first.absoluteString ?: [NSString stringWithUTF8String:source];
    doc = [[doc stringByReplacingOccurrencesOfString:@"&" withString:@"&amp;"] stringByReplacingOccurrencesOfString:@"\"" withString:@"&quot;"];
    NSString *asset=hasFiles ? (saved.entry ? @" bb-asset: koala-preview:" : @" bb-asset:") : @"";
    NSString *connect=measure.steps ? @"blob: data:" : hasFiles ? @"" : @"'none'";
    NSString *script=measure.research && !measure.interactive ? @"'none'" : @"'unsafe-inline'";
    if (measure.bundle) {
        connect=@"bb-asset:";
        script=@"'unsafe-inline' bb-asset:";
    }
    NSString *html = [NSString stringWithFormat:
        @"<!doctype html><meta http-equiv='Content-Security-Policy' content=\"default-src 'none'; base-uri 'none';"
        @" connect-src %@%@; form-action 'none'; img-src data: blob:%@; style-src 'unsafe-inline'%@;"
        @" font-src data:%@; script-src %@%@; media-src %@; frame-src about:%@; object-src 'none'\">"
        @"<style>body{margin:0}iframe{width:100%%;height:100%%;position:absolute;border:0}</style>"
        @"<iframe sandbox='allow-scripts' referrerpolicy='no-referrer' %@=\"%@\"></iframe>",
        connect,asset,asset,asset,asset,script,asset,hasFiles ? asset : @"'none'", first ? asset : @"", first ? @"src" : @"srcdoc", doc];
    [view loadHTMLString:html baseURL:base];
    return view;
}
#ifdef BB_SNAPSHOTS
// Captures can have different monitor profiles. Decode both to sRGB at
// their original pixel dimensions before measuring any layout differences.
int bb_srgb(const char *file, uint32_t width, uint32_t height, uint8_t *bytes, size_t capacity) {
    if (!file || !bytes || !width || !height || width > 4720 || height > 2992 ||
        capacity != (size_t)width * height * 4) return 0;
    CGDataProviderRef source = CGDataProviderCreateWithFilename(file);
    if (!source) return 0;
    CGImageRef image = CGImageCreateWithPNGDataProvider(source, NULL, false, kCGRenderingIntentDefault);
    CGDataProviderRelease(source);
    if (!image) return 0;
    int ok = 0;
    if (CGImageGetWidth(image) == width && CGImageGetHeight(image) == height) {
        CGColorSpaceRef space = CGColorSpaceCreateWithName(kCGColorSpaceSRGB);
        CGContextRef context = space ? CGBitmapContextCreate(bytes, width, height, 8, 4 * width, space,
            kCGBitmapByteOrder32Big | kCGImageAlphaPremultipliedLast) : NULL;
        if (space) CGColorSpaceRelease(space);
        if (context) {
            CGContextSetInterpolationQuality(context, kCGInterpolationNone);
            CGContextDrawImage(context, CGRectMake(0, 0, width, height), image);
            CGContextRelease(context);
            ok = 1;
        }
    }
    CGImageRelease(image);
    return ok;
}
static __weak BBPage *fixture;
#endif
static __weak BBPage *preview;
int bb_page_history(int action) {
    BBPage *page=preview;
    if (action==1 && page.canGoBack) [page goBack];
    if (action==2 && page.canGoForward) [page goForward];
    return (page.canGoBack ? 1 : 0) | (page.canGoForward ? 2 : 0) | (page.failed ? 4 : 0);
}
const char *bb_page_storage(const char *token) {
    BBStorage *store=preview.storage;
    if(!store.changed || !token || ![store.token isEqualToString:[NSString stringWithUTF8String:token]]) return NULL;
    store.changed=NO;
    return store.latest.UTF8String;
}
void *bb_page(const char *source, int width,const char *assets,const char *initial,const char *token,const char *address) {
    if (!address) return NULL;
    NSString *url=[NSString stringWithUTF8String:address];
    if (!url || [url rangeOfString:@"^koala-preview://[0-9a-f]{40}/index[.]html$" options:NSRegularExpressionSearch].length!=url.length || !url.length) return NULL;
    BBStorage *store=[BBStorage new];
    store.entry=[NSURL URLWithString:url];
    if (!store.entry) return NULL;
    store.token=[NSString stringWithUTF8String:token];
    store.latest=[NSString stringWithUTF8String:initial];
    BBPage *v=render(source,nil,NSZeroRect,width,assets,store);
    preview=v;
#ifdef BB_SNAPSHOTS
    fixture=v;
#endif
    return (__bridge_retained void *)v;
}
// Separate review surface. Never take ownership of Workspace history or storage.
void *bb_public_copy(const char *source,const char *assets) {
    BBPage *v=render(source,nil,NSZeroRect,0,assets,nil);
#ifdef BB_SNAPSHOTS
    fixture=v;
#endif
    return (__bridge_retained void *)v;
}
int bb_research(const char *source,int width,int top,const uint16_t *toggles,size_t count,const uint8_t *fields,size_t length,bool interactive) {
    @autoreleasepool {
        [NSApplication.sharedApplication setActivationPolicy:NSApplicationActivationPolicyProhibited];
        BBMeasure *measure=[BBMeasure new];
        measure.research=YES;
        NSMutableArray *positions=[NSMutableArray new];
        for(size_t i=0;i<count;i++) [positions addObject:@(toggles[i])];
        measure.toggles=positions;
        measure.interactive=interactive;
        if (top>=0 || interactive) {
            if (top>=0) measure.researchTop=@(top);
            if (!length || length>(interactive ? 4194304 : 524288)) return 1;
            NSData *bytes=[NSData dataWithBytes:fields length:length];
            id values=[NSJSONSerialization JSONObjectWithData:bytes options:0 error:nil];
            if (interactive && [values isKindOfClass:NSDictionary.class]) {
                NSDictionary *bundle=values[@"bundle"];
                if (![bundle isKindOfClass:NSDictionary.class] ||
                    ![bundle[@"base"] isKindOfClass:NSString.class] ||
                    ![bundle[@"base"] hasPrefix:@"/"] ||
                    ![bundle[@"files"] isKindOfClass:NSDictionary.class] ||
                    [bundle[@"files"] count]>16) return 1;
                measure.bundle=bundle;
                values=values[@"events"];
            }
            if (![values isKindOfClass:NSArray.class] || [values count]>100) return 1;
            measure.researchFields=values;
        }
        BBPage *page=render(source,measure,NSMakeRect(0,0,width,900),0,NULL,nil);
        NSDate *end=[NSDate dateWithTimeIntervalSinceNow:8];
        while (!measure.report && end.timeIntervalSinceNow>0)
            [NSRunLoop.mainRunLoop runUntilDate:[NSDate dateWithTimeIntervalSinceNow:.025]];
        if (!measure.report) return 1;
        NSMutableDictionary *result=[measure.report mutableCopy];
        if (measure.missing) result[@"resources"]=measure.missing.array;
        if (top>=0 && ![result[@"gated"] boolValue]) {
            // Only this process's network-disabled research frame. Never capture
            // the user's desktop, a manual Workspace tab, or a different page.
            if (![result[@"scrollTop"] isEqual:@(top)] || page.isLoading) return 1;
            __block BOOL done=NO;
            __block NSData *png=nil;
            WKSnapshotConfiguration *config=[WKSnapshotConfiguration new];
            config.snapshotWidth=@1440;
            [page takeSnapshotWithConfiguration:config completionHandler:^(NSImage *image,NSError *error) {
                if (!error && image) {
                    NSBitmapImageRep *bitmap=[NSBitmapImageRep imageRepWithData:image.TIFFRepresentation];
                    png=[bitmap representationUsingType:NSBitmapImageFileTypePNG properties:@{}];
                }
                done=YES;
            }];
            while (!done && end.timeIntervalSinceNow>0)
                [NSRunLoop.mainRunLoop runUntilDate:[NSDate dateWithTimeIntervalSinceNow:.025]];
            if (!png.length || png.length>16777216 || page.isLoading) return 1;
            result[@"viewportPNG"]=[png base64EncodedStringWithOptions:0];
        }
        [page stopLoading];
        NSData *data=[NSJSONSerialization dataWithJSONObject:result options:0 error:nil];
        if (!data || data.length>(top>=0 ? 27262976 : 4194304)) return 1;
        [NSFileHandle.fileHandleWithStandardOutput writeData:data];
        return 0;
    }
}
int bb_audit(const char *source,const char *plan,const char *assets) {
    @autoreleasepool {
        [NSApplication.sharedApplication setActivationPolicy:NSApplicationActivationPolicyProhibited];
        BBMeasure *desktop = [BBMeasure new], *mobile = [BBMeasure new];
        if (plan) {
            NSData *data=[[NSString stringWithUTF8String:plan] dataUsingEncoding:NSUTF8StringEncoding];
            NSArray *steps=[NSJSONSerialization JSONObjectWithData:data options:0 error:nil];
            if (![steps isKindOfClass:NSArray.class]) return 1;
            desktop.steps=mobile.steps=steps;
        }
        BBPage *a = render(source, desktop, NSMakeRect(0,0,1440,900),0,assets,nil);
        BBPage *b = render(source, mobile, NSMakeRect(0,0,390,844),0,assets,nil);
        NSDate *end = [NSDate dateWithTimeIntervalSinceNow:plan ? 18 : 8];
        while ((!desktop.report || !mobile.report) && end.timeIntervalSinceNow>0) {
            [NSRunLoop.mainRunLoop runUntilDate:[NSDate dateWithTimeIntervalSinceNow:.025]];
        }
        [a stopLoading]; [b stopLoading];
        if (!desktop.report || !mobile.report) return 1;
        NSData *data = [NSJSONSerialization dataWithJSONObject:@[desktop.report,mobile.report] options:0 error:nil];
        if (!data) return 1;
        [NSFileHandle.fileHandleWithStandardOutput writeData:data];
        return 0;
    }
}
void bb_release(void *view) { CFRelease(view); }
#ifdef BB_SNAPSHOTS
// Run in a disposable process. No profile, keychain, network or user window.
static int verifyBrowserSessions(void);
int bb_verify_storage(void) {
    @autoreleasepool {
        [NSApplication.sharedApplication setActivationPolicy:NSApplicationActivationPolicyProhibited];
        NSString *seed=@"[]";
        const char *entry="koala-preview://1111111111111111111111111111111111111111/index.html";
        if (bb_page("",0,NULL,"[]","owner","https://example.org/")) return 51;
        for(int i=0;i<3;i++){
            const char *documents[]={
                "<script>sessionStorage.setItem('session','hidden');localStorage.setItem('one','saved');</script>",
                "<script>if(localStorage.getItem('one')==='saved' && sessionStorage.getItem('session')===null && !window.webkit?.messageHandlers?.previewValues)localStorage.setItem('two','ok');</script>",
                "<script>if(localStorage.two==='ok')localStorage.clear();</script>"
            };
            void *handle=bb_page(documents[i],0,NULL,seed.UTF8String,"owner",entry);
            if (!handle) return 10+i;
            BBPage *view=(__bridge BBPage *)handle;
            view.frame=NSMakeRect(0,0,600,400);
            NSDate *until=[NSDate dateWithTimeIntervalSinceNow:5];
            while(!view.storage.changed && !view.failed && until.timeIntervalSinceNow>0)
                [NSRunLoop.currentRunLoop runUntilDate:[NSDate dateWithTimeIntervalSinceNow:0.02]];
            if (![view.URL.absoluteString isEqualToString:[NSString stringWithUTF8String:entry]]) return 60+i;
            if (bb_page_storage("other")!=NULL) return 20+i;
            const char *value=bb_page_storage("owner");
            if(!value || bb_page_storage("owner")!=NULL) return 30+i;
            seed=[NSString stringWithUTF8String:value];
            if ([seed containsString:@"hidden"]) return 40+i;
            bb_release(handle);
        }
        if (![seed isEqualToString:@"[]"]) return 50;
        const char *probe="<script>Promise.all([fetch('check.txt').then(r=>r.text()),"
            "fetch('koala-preview://2222222222222222222222222222222222222222/check.txt').then(()=>false,()=>true)])"
            ".then(([text,denied])=>{if(text==='ok'&&denied)localStorage.setItem('isolated','yes')});</script>";
        void *handle=bb_page(probe,0,"{\"check.txt\":[\"text/plain\",\"b2s=\"]}","[]","assets",entry);
        if(!handle) return 70;
        BBPage *view=(__bridge BBPage *)handle;
        view.frame=NSMakeRect(0,0,600,400);
        NSDate *until=[NSDate dateWithTimeIntervalSinceNow:5];
        while(!view.storage.changed && !view.failed && until.timeIntervalSinceNow>0)
            [NSRunLoop.currentRunLoop runUntilDate:[NSDate dateWithTimeIntervalSinceNow:0.02]];
        const char *record=bb_page_storage("assets");
        BOOL ok=record && !strcmp(record,"[[\"isolated\",\"yes\"]]");
        bb_release(handle);
        if (!ok) return 71;
        // A saved preview uses a different scheme from the disposable checker.
        // Check a real page transition and ensure the child cannot see a host API.
        NSString *destination=@"<script>if(sessionStorage.getItem('x')==='1' && localStorage.getItem('start')==='y' && !window.webkit?.messageHandlers?.previewValues) localStorage.setItem('end','y')</script>";
        NSString *files=[NSString stringWithFormat:@"{\"next.html\":[\"text/html\",\"%@\"]}",[[destination dataUsingEncoding:NSUTF8StringEncoding] base64EncodedStringWithOptions:0]];
        handle=bb_page("<script>sessionStorage.setItem('x','1');location.assign('next.html')</script>",0,files.UTF8String,"[[\"start\",\"y\"]]","multi",entry);
        if(!handle) return 72;
        view=(__bridge BBPage *)handle;
        view.frame=NSMakeRect(0,0,600,400);
        until=[NSDate dateWithTimeIntervalSinceNow:5];
        while(!view.storage.changed && !view.failed && until.timeIntervalSinceNow>0)
            [NSRunLoop.currentRunLoop runUntilDate:[NSDate dateWithTimeIntervalSinceNow:0.02]];
        record=bb_page_storage("multi");
        ok=record && !strcmp(record,"[[\"start\",\"y\"],[\"end\",\"y\"]]");
        bb_release(handle);
        return ok ? verifyBrowserSessions() : 73;
    }
}
#endif

static AVAudioEngine *audio;
static SFSpeechAudioBufferRecognitionRequest *request;
static SFSpeechRecognitionTask *task;
static SFSpeechRecognizer *recognizer;
static NSString *transcription;
static NSString *failure;
static NSUInteger generation;
static BOOL tapping;
static BOOL listening;
static void finish(NSString *error) {
    generation++;
    if (tapping) { [audio.inputNode removeTapOnBus:0]; tapping = NO; }
    [audio stop]; [request endAudio]; [task cancel];
    audio=nil; request=nil; task=nil; recognizer=nil; listening=NO;
    failure=error;
}
void bb_stop(void) {finish(nil);}
void bb_dictate(void) {
    finish(nil); transcription=@""; listening=YES;
    NSUInteger current=generation;
    [SFSpeechRecognizer requestAuthorization:^(SFSpeechRecognizerAuthorizationStatus status){
        dispatch_async(dispatch_get_main_queue(),^{
            if(current!=generation)return;
            if(status!=SFSpeechRecognizerAuthorizationStatusAuthorized){finish(@"Allow Speech Recognition in System Settings.");return;}
            [AVCaptureDevice requestAccessForMediaType:AVMediaTypeAudio completionHandler:^(BOOL granted){
                dispatch_async(dispatch_get_main_queue(),^{
                    if(current!=generation)return;
                    if(!granted){finish(@"Allow microphone access in System Settings.");return;}
                    recognizer=[[SFSpeechRecognizer alloc] initWithLocale:NSLocale.currentLocale];
                    if(!recognizer.supportsOnDeviceRecognition){finish(@"On-device speech recognition is unavailable for this language.");return;}
                    audio=[AVAudioEngine new];
                    AVAudioFormat *format=[audio.inputNode outputFormatForBus:0];
                    if(format.sampleRate<=0||format.channelCount==0){finish(@"Check the microphone.");return;}
                    request=[SFSpeechAudioBufferRecognitionRequest new];
                    request.requiresOnDeviceRecognition=YES;
                    request.shouldReportPartialResults=YES;
                    SFSpeechAudioBufferRecognitionRequest *target=request;
                    [audio.inputNode installTapOnBus:0 bufferSize:1024 format:format block:^(AVAudioPCMBuffer *buffer, AVAudioTime *time){(void)time;[target appendAudioPCMBuffer:buffer];}];
                    tapping=YES;
                    task=[recognizer recognitionTaskWithRequest:request resultHandler:^(SFSpeechRecognitionResult *result,NSError *error){
                        dispatch_async(dispatch_get_main_queue(),^{
                            if(current!=generation)return;
                            if(result) transcription=result.bestTranscription.formattedString;
                            if(result.isFinal||error)finish(error.localizedDescription);
                        });
                    }];
                    NSError *err=nil;
                    if(![audio startAndReturnError:&err])finish(err.localizedDescription);
                    dispatch_after(dispatch_time(DISPATCH_TIME_NOW,60*NSEC_PER_SEC),dispatch_get_main_queue(),^{if(current==generation)finish(nil);});
                });
            }];
        });
    }];
}
const char *bb_words(void){return (transcription?:@"").UTF8String;}
const char *bb_speech_error(void){return (failure?:@"").UTF8String;}
int bb_listening(void){return listening;}

#ifdef BB_SNAPSHOTS
// Only snapshot builds can capture the synthetic document. GPUI's GPU
// readback has a transparent hole where AppKit composites its child view.
static int captureState;
int bb_capture(const char *filename, double *bounds) {
    static NSRect rect;
    if (captureState==2) {
        bounds[0]=rect.origin.x; bounds[1]=rect.origin.y;
        bounds[2]=rect.size.width; bounds[3]=rect.size.height;
        return 2;
    }
    if (captureState) return captureState;
    BBPage *view = fixture;
    NSView *root = view.window.contentView;
    if (!root || view.isLoading || view.bounds.size.width<1) return 0;
    rect=[view convertRect:view.bounds toView:root];
    if (!root.isFlipped) rect.origin.y=root.bounds.size.height-NSMaxY(rect);
    NSString *path=[NSString stringWithUTF8String:filename];
    captureState=1;
    [view takeSnapshotWithConfiguration:nil completionHandler:^(NSImage *image,NSError *error){
        if(error || !image){captureState=-1;return;}
        NSBitmapImageRep *bits=[NSBitmapImageRep imageRepWithData:image.TIFFRepresentation];
        NSData *data=[bits representationUsingType:NSBitmapImageFileTypePNG properties:@{}];
        captureState=[data writeToFile:path atomically:YES]?2:-1;
    }];
    return 1;
}
#endif

// User navigation only. This browser never shares its website data store with
// saved pages, measurement workers or any model and connector operations.
static char BBAddressContext;
@interface BBBrowser : WKWebView <WKNavigationDelegate>
@property(strong) WKNavigation *currentLoad;
@property(copy) NSString *problem;
@property BOOL finished;
@property NSUInteger navigation;
@property NSUInteger review;
@property(copy) NSString *reviewText;
@end
@implementation BBBrowser
- (void)invalidateReview {
    self.navigation++;
    self.review++;
    self.reviewText=nil;
}
// Fragment changes and history.pushState do not start a provisional load.
// Invalidate the old review even if the page returns to its original URL
// before the next GPUI update.
- (void)observeValueForKeyPath:(NSString *)keyPath ofObject:(id)object change:(NSDictionary *)change context:(void *)context {
    if (context != &BBAddressContext) {
        [super observeValueForKeyPath:keyPath ofObject:object change:change context:context];
        return;
    }
    if (self.finished && ![change[NSKeyValueChangeOldKey] isEqual:change[NSKeyValueChangeNewKey]])
        [self invalidateReview];
}
- (void)dealloc {
    [self removeObserver:self forKeyPath:@"URL" context:&BBAddressContext];
}
- (void)webViewWebContentProcessDidTerminate:(WKWebView *)view {
    self.currentLoad=nil;
    self.finished=NO;
    [self invalidateReview];
    self.problem=@"The website stopped. Reload the page.";
}
- (void)webView:(WKWebView *)view decidePolicyForNavigationAction:(WKNavigationAction *)action decisionHandler:(void (^)(WKNavigationActionPolicy))reply {
    (void)view;
    NSURL *u=action.request.URL;
    BOOL allowed=[u.scheme.lowercaseString isEqualToString:@"https"] && u.host.length &&
       !u.user && !u.password && (!u.port || u.port.integerValue == 443) && action.targetFrame != nil;
    if (!allowed && action.targetFrame.isMainFrame) self.problem=@"Only HTTPS addresses are available.";
    reply(allowed ? WKNavigationActionPolicyAllow : WKNavigationActionPolicyCancel);
}
- (void)webView:(WKWebView *)view didStartProvisionalNavigation:(WKNavigation *)navigation {
    self.currentLoad=navigation;
    self.problem=nil;
    self.finished=NO;
    [self invalidateReview];
}
- (void)webView:(WKWebView *)view decidePolicyForNavigationResponse:(WKNavigationResponse *)response decisionHandler:(void (^)(WKNavigationResponsePolicy))reply {
    (void)view;
    if (response.isForMainFrame && [response.response isKindOfClass:NSHTTPURLResponse.class]) {
        NSInteger status=((NSHTTPURLResponse *)response.response).statusCode;
        if (status >= 400) self.problem=[NSString stringWithFormat:@"The website returned HTTP %ld.",(long)status];
    }
    reply(WKNavigationResponsePolicyAllow);
}
- (void)webView:(WKWebView *)view didFinishNavigation:(WKNavigation *)navigation {
    if (navigation != self.currentLoad) return;
    self.currentLoad=nil;
    self.finished=self.problem==nil;
}
- (void)webView:(WKWebView *)view didFailProvisionalNavigation:(WKNavigation *)navigation withError:(NSError *)error {
    if (navigation != self.currentLoad) return;
    self.currentLoad=nil;
    self.finished=NO;
    if (![error.domain isEqual:NSURLErrorDomain] || error.code != NSURLErrorCancelled)
        self.problem=error.localizedDescription;
}
- (void)webView:(WKWebView *)view didFailNavigation:(WKNavigation *)navigation withError:(NSError *)error {
    [self webView:view didFailProvisionalNavigation:navigation withError:error];
}
@end
static __weak BBBrowser *browser;
void *bb_browser_session(void) {
    return (__bridge_retained void *)WKWebsiteDataStore.nonPersistentDataStore;
}
void *bb_browser(void *session) {
    WKWebViewConfiguration *config=[WKWebViewConfiguration new];
    config.websiteDataStore=session ? (__bridge WKWebsiteDataStore *)session : WKWebsiteDataStore.nonPersistentDataStore;
    config.preferences.javaScriptCanOpenWindowsAutomatically=NO;
    config.mediaTypesRequiringUserActionForPlayback=WKAudiovisualMediaTypeAll;
    BBBrowser *v=[[BBBrowser alloc] initWithFrame:NSZeroRect configuration:config];
    [v addObserver:v forKeyPath:@"URL" options:NSKeyValueObservingOptionOld|NSKeyValueObservingOptionNew context:&BBAddressContext];
    v.navigationDelegate=v;
    v.allowsBackForwardNavigationGestures=YES;
    browser=v;
    return (__bridge_retained void *)v;
}
void bb_navigate(int action,const char *address) {
    BBBrowser *v=browser;
    if (!v) return;
    switch(action) {
        case 1: [v goBack]; break;
        case 2: [v goForward]; break;
        case 3: [v reload]; break;
        case 4: [v stopLoading]; break;
        default: {
#ifndef BB_SNAPSHOTS
            NSURL *url=[NSURL URLWithString:[NSString stringWithUTF8String:address]];
            if (url) [v loadRequest:[NSURLRequest requestWithURL:url]];
#else
            (void)address;
#endif
        }
    }
}
const char *bb_browser_state(void) {
    BBBrowser *v=browser;
    NSDictionary *info=@{@"url":v.URL.absoluteString?:@"",@"loading":@(v.isLoading),@"finished":@(v.finished),
                         @"navigation":@(v.navigation),@"back":@(v.canGoBack),@"forward":@(v.canGoForward),@"error":v.problem?:@""};
    NSData *data=[NSJSONSerialization dataWithJSONObject:info options:0 error:nil];
    static NSString *json; json=[[NSString alloc] initWithData:data encoding:NSUTF8StringEncoding];
    return json.UTF8String;
}
int bb_reduce_motion(void) { return NSWorkspace.sharedWorkspace.accessibilityDisplayShouldReduceMotion ? 1 : 0; }

// This local preview requires a click in the GPUI window. It never exposes
// cookies, storage, form values, subframes, markup or page-world bindings.
int bb_review_start(const char *address, uint64_t navigation) {
    BBBrowser *v=browser;
    NSString *url=[NSString stringWithUTF8String:address];
    if (!v || !v.finished || v.isLoading || v.problem || v.navigation!=navigation ||
        ![v.URL.absoluteString isEqualToString:url]) return 0;
    v.reviewText=nil;
    NSUInteger ticket=++v.review;
    NSString *script=
        @"(()=>{const b=document.body;if(!b||document.readyState!=='complete')return null;"
        "const hiddenOrSensitive='input[type=password],input[autocomplete=one-time-code],textarea,[contenteditable]:not([contenteditable=false]),iframe[src*=captcha i],iframe[src*=\"challenges.\" i]';"
        "if([...b.querySelectorAll(hiddenOrSensitive)].some(x=>x.getClientRects().length))return null;"
        "const text=b.innerText.trim();"
        "if(!text||/verify you are human|checking your browser|enable javascript and cookies to continue|sign in to continue|restricted access|access denied/i.test(text))return null;"
        "const links=[];for(const a of document.querySelectorAll('a[href]')){"
        "if(links.length===100)break;"
        "if(!(a instanceof HTMLAnchorElement)||a.hasAttribute('download')||a.closest('form,[hidden],[inert],[aria-hidden=true i]')||"
        "!a.getClientRects().length||!a.checkVisibility?.({opacityProperty:true,visibilityProperty:true}))continue;"
        "const label=a.innerText.trim().replace(/\\s+/g,' ');"
        "if(!label||label.length>100||a.origin!==location.origin||a.username||a.password||"
        "a.search||a.hash||a.href.length>512||a.href===location.href)continue;"
        "links.push({href:a.href,label})}"
        "return {url:location.href,text:Array.from(text.slice(0,400000)).slice(0,200000).join(''),links};})()";
    [v evaluateJavaScript:script inFrame:nil inContentWorld:WKContentWorld.defaultClientWorld
        completionHandler:^(id result,NSError *error){
            if (ticket!=v.review) return;
            v.reviewText=@"{}";
            if (error || !v.finished || v.isLoading || v.problem || v.navigation!=navigation ||
                ![v.URL.absoluteString isEqualToString:url] || ![result isKindOfClass:NSDictionary.class] ||
                ![url isEqualToString:result[@"url"]] || ![result[@"text"] isKindOfClass:NSString.class]) return;
            NSData *data=[NSJSONSerialization dataWithJSONObject:result options:0 error:nil];
            if (data.length && data.length<2097152)
                v.reviewText=[[NSString alloc] initWithData:data encoding:NSUTF8StringEncoding];
        }];
    return 1;
}
const char *bb_review_text(void) { return browser.reviewText.UTF8String; }
void bb_review_clear(void) {
    BBBrowser *v=browser;
    v.review++;
    v.reviewText=nil;
}
#ifdef BB_SNAPSHOTS
// The fixture never makes a network request. Exercise WebKit's real
// ephemeral cookie store, a form and a reload in a replacement view.
static int verifyBrowserSessions(void) {
    void *store=bb_browser_session();
    int status=0;
    for(int i=0;i<4;i++) {
        void *handle=bb_browser(i==1 || i==3 ? NULL : store);
        BBBrowser *v=(__bridge BBBrowser *)handle;
        v.frame=NSMakeRect(0,0,800,600);
        if(v.configuration.websiteDataStore.isPersistent){status=74;bb_release(handle);break;}
        NSString *html=@"<!doctype html><meta http-equiv='Content-Security-Policy' content=\"default-src 'none';script-src 'unsafe-inline';form-action 'none'\">"
            "<body><form><button>Sign in</button></form><output></output><script>"
            "const out=document.querySelector('output');function show(){out.textContent=document.cookie.includes('demo=active')?'Account':'Guest'}"
            "document.querySelector('form').onsubmit=e=>{e.preventDefault();document.cookie='demo=active; Secure; SameSite=Strict; Path=/';show()};show();</script>";
        [v loadHTMLString:html baseURL:[NSURL URLWithString:@"https://example.invalid/"]];
        NSDate *limit=[NSDate dateWithTimeIntervalSinceNow:6];
        while(!v.finished && !v.problem && limit.timeIntervalSinceNow>0)
            [NSRunLoop.mainRunLoop runUntilDate:[NSDate dateWithTimeIntervalSinceNow:.02]];
        __block NSString *value=nil;
        NSString *read=@"document.querySelector('output').textContent";
        [v evaluateJavaScript:i==0 ? [@"document.querySelector('button').click();" stringByAppendingString:read] : read
            completionHandler:^(id result,NSError *error){value=error ? @"failed" : result;}];
        while(!value && limit.timeIntervalSinceNow>0)
            [NSRunLoop.mainRunLoop runUntilDate:[NSDate dateWithTimeIntervalSinceNow:.02]];
        if(![value isEqual:i==0||i==2 ? @"Account" : @"Guest"]) status=75+i;
        bb_release(handle);
        if(status)break;
    }
    bb_release(store);
    return status;
}
void bb_review_history_fixture(void) {
    [browser evaluateJavaScript:@"history.replaceState(null,'','#part');history.replaceState(null,'',location.pathname+location.search)" completionHandler:nil];
}
void bb_review_fixture(const char *markup,const char *url) {
    [browser loadHTMLString:[NSString stringWithUTF8String:markup] baseURL:[NSURL URLWithString:[NSString stringWithUTF8String:url]]];
}
#endif

// Called on the main thread before opening a profile or scheduling work.
int32_t koala_import_prompt(const char *error) {
    @autoreleasepool {
        NSAlert *alert = [[NSAlert alloc] init];
        if (error) {
            alert.messageText = @"Koala could not import the workspace";
            alert.informativeText = [NSString stringWithUTF8String:error];
            [alert addButtonWithTitle:@"Quit"];
        } else {
            alert.messageText = @"Import your Backbone GPUI workspace?";
            alert.informativeText = @"Import copies your data and keys. Your original workspace stays in place. Saved schedules can run when Koala opens.";
            [alert addButtonWithTitle:@"Import"];
            [alert addButtonWithTitle:@"Start Empty"];
            [alert addButtonWithTitle:@"Quit"];
        }
        return (int32_t)([alert runModal] - NSAlertFirstButtonReturn + 1);
    }
}
