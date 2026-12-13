// Loaded only in prefix-apple-db by lsd, Dock and the URL lookup probe. Both fallbacks
// try Apple's implementation first and are confined to the VM test fixtures.
#include <errno.h>
#include <stdio.h>
#include <string.h>
#include <unistd.h>

#import <Foundation/Foundation.h>
#import <objc/runtime.h>
#include <sys/stat.h>

typedef BOOL (*Replace)(id, SEL, NSURL *, NSURL *, NSString *, NSFileManagerItemReplacementOptions, NSURL **, NSError **);
static Replace original;

// The second save fails inside Foundation with a nested ENOSYS. Use one
// same-directory rename only for equivalent regular files in our test vault.
static BOOL replace(id self, SEL cmd, NSURL *dest, NSURL *src, NSString *backup,
                    NSFileManagerItemReplacementOptions options, NSURL **result, NSError **error) {
    if (backup || options || result || !dest.isFileURL || !src.isFileURL ||
        ![dest.path isEqualToString:@"/var/folders/zz/zyxvpxvq6csfxvn_n0000000000000/0/com.apple.LaunchServices.dv/com.apple.LaunchServices-2549-v2.csstore"] ||
        ![src.path.stringByDeletingLastPathComponent isEqual:dest.path.stringByDeletingLastPathComponent] ||
        ![src.lastPathComponent hasPrefix:@"com.apple.LaunchServices-2549-v2("] ||
        ![src.lastPathComponent hasSuffix:@"~).csstore"])
        return original(self, cmd, dest, src, backup, options, result, error);
    NSError *failure = nil;
    if (original(self, cmd, dest, src, backup, options, result, &failure)) return YES;
    NSError *cause = failure;
    while (cause.userInfo[NSUnderlyingErrorKey]) cause = cause.userInfo[NSUnderlyingErrorKey];
    if (![cause.domain isEqual:NSPOSIXErrorDomain] || cause.code != ENOSYS) {
        if (error) *error = failure;
        return NO;
    }
    struct stat a, b;
    const char *from = src.fileSystemRepresentation, *to = dest.fileSystemRepresentation;
    if (lstat(from, &a) == 0 && lstat(to, &b) == 0 && S_ISREG(a.st_mode) && S_ISREG(b.st_mode) &&
        a.st_uid == b.st_uid && a.st_gid == b.st_gid && a.st_mode == b.st_mode &&
        rename(from, to) == 0) {
        fprintf(stderr, "[db-file] replaced %s with rename after ENOSYS\n", to);
        return YES;
    }
    if (error) *error = failure;
    return NO;
}

// 20G1443 FSNode checks bundle reads during registration (-10659)
// and metadata reads during lookup of a stored binding (-43).
// Only translate self checks for the two trees verified by the runner.
// Never answer for another audit token or grant write access.
typedef BOOL (*ReadURL)(id, SEL, NSURL *, const audit_token_t *);
static ReadURL originalRead, originalMetadata;

static BOOL readURL(id self, SEL cmd, NSURL *url, const audit_token_t *token) {
    ReadURL check = cmd == sel_registerName("canReadURL:fromSandboxWithAuditToken:")
        ? originalRead : originalMetadata;
    if (check(self, cmd, url, token)) return YES;
    if (token || !url.isFileURL || url.host.length) return NO;
    NSString *path = url.path;
    if (![path isEqualToString:@"/System/Applications/Calculator.app"] &&
        ![path isEqualToString:@"/System/Applications/TextEdit.app"]) return NO;

    const char *dir = path.fileSystemRepresentation;
    struct stat st;
    if (!dir || lstat(dir, &st) || !S_ISDIR(st.st_mode) || access(dir, R_OK | X_OK)) return NO;
    fprintf(stderr, "[db-bundle] readable directory %s\n", dir);
    return YES;
}

__attribute__((constructor)) static void install(void) {
    Method node = class_getClassMethod(objc_getClass("FSNode"),
        sel_registerName("canReadURL:fromSandboxWithAuditToken:"));
    if (node && strcmp(method_getTypeEncoding(node), "c32@0:8@16r^{?=[8I]}24") == 0)
        originalRead = (ReadURL)method_setImplementation(node, (IMP)readURL);

    Method metadata = class_getClassMethod(objc_getClass("FSNode"),
        sel_registerName("canReadMetadataOfURL:fromSandboxWithAuditToken:"));
    if (metadata && strcmp(method_getTypeEncoding(metadata), "c32@0:8@16r^{?=[8I]}24") == 0)
        originalMetadata = (ReadURL)method_setImplementation(metadata, (IMP)readURL);

    if (strcmp(getprogname(), "lsd") != 0) return;
    Method m = class_getInstanceMethod([NSFileManager class],
        @selector(replaceItemAtURL:withItemAtURL:backupItemName:options:resultingItemURL:error:));
    if (m) original = (Replace)method_setImplementation(m, (IMP)replace);
}
