#import <Foundation/Foundation.h>
#import <JavaScriptCore/JavaScriptCore.h>

// A worker owns each fresh VM. No filesystem, network or native callbacks are exposed.
char *bb_highlight(const uint8_t *program, size_t length, const uint8_t *name, size_t nameLength,
                   const uint8_t *text, size_t textLength) {
    @autoreleasepool {
        NSString *library = [[NSString alloc] initWithBytes:program length:length encoding:NSUTF8StringEncoding];
        NSString *file = [[NSString alloc] initWithBytes:name length:nameLength encoding:NSUTF8StringEncoding];
        NSString *source = [[NSString alloc] initWithBytes:text length:textLength encoding:NSUTF8StringEncoding];
        if (!library || !file || !source) return NULL;
        JSContext *context = [[JSContext alloc] init];
        [context evaluateScript:library];
        if (context.exception) return NULL;
        JSValue *result = [context[@"koalaTokens"] callWithArguments:@[file,source]];
        if (context.exception || !result.isString) return NULL;
        const char *colors = result.toString.UTF8String;
        return colors ? strdup(colors) : NULL;
    }
}
void bb_release_tokens(char *value) {
    free(value);
}
