// Verify Big Sur LaunchServices can resolve both staged apps after they quit.
#import <CoreServices/CoreServices.h>
#import <Foundation/Foundation.h>

static BOOL resolves(NSString *identifier, NSString *expected) {
    CFErrorRef error = NULL;
    CFArrayRef urls = LSCopyApplicationURLsForBundleIdentifier((CFStringRef)identifier, &error);
    BOOL found = NO;
    for (NSURL *url in (NSArray *)urls) {
        printf("LOOKUP %s %s\n", identifier.UTF8String, url.absoluteString.UTF8String);
        if (url.isFileURL && [url.path isEqualToString:expected]) found = YES;
    }
    if (!found) fprintf(stderr, "Missing %s: %s\n", identifier.UTF8String,
                        error ? [(NSError *)error description].UTF8String : "no matching URL");
    if (error) CFRelease(error);
    if (urls) CFRelease(urls);
    return found;
}

int main(void) {
    @autoreleasepool {
        BOOL calculator = resolves(@"com.apple.calculator", @"/System/Applications/Calculator.app");
        BOOL textEdit = resolves(@"com.apple.TextEdit", @"/System/Applications/TextEdit.app");
        return calculator && textEdit ? 0 : 1;
    }
}
