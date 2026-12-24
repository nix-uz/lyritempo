#include <CoreText/CoreText.h>
#include <CoreGraphics/CoreGraphics.h>

int lyri_raster(const char *text, unsigned char *pixels, int width, int height, int *baseline) {
    CGColorSpaceRef gray = CGColorSpaceCreateDeviceGray();
    CGContextRef ctx = CGBitmapContextCreate(pixels, width, height, 8, width, gray, kCGImageAlphaNone);
    CGColorSpaceRelease(gray);
    if (!ctx) return 0;

    CFStringRef string = CFStringCreateWithCString(NULL, text, kCFStringEncodingUTF8);
    CTFontRef font = CTFontCreateWithName(CFSTR("HelveticaNeue-Medium"), 64, NULL);
    const void *keys[] = { kCTFontAttributeName, kCTForegroundColorFromContextAttributeName };
    const void *values[] = { font, kCFBooleanTrue };
    CFDictionaryRef attrs = CFDictionaryCreate(NULL, keys, values, 2,
        &kCFTypeDictionaryKeyCallBacks, &kCFTypeDictionaryValueCallBacks);
    CFAttributedStringRef run = CFAttributedStringCreate(NULL, string, attrs);
    CTLineRef line = CTLineCreateWithAttributedString(run);
    CGRect ink = CGRectIntegral(CTLineGetImageBounds(line, ctx));
    int ok = !CGRectIsEmpty(ink) && ink.size.width < width && ink.size.height < height;
    if (ok) {
        CGContextSetGrayFillColor(ctx, 1, 1);
        *baseline = 1 + (int)CGRectGetMaxY(ink);
        CGContextSetTextPosition(ctx, 1 - ink.origin.x, height - *baseline);
        CTLineDraw(line, ctx);
        CGContextFlush(ctx);
    }
    CFRelease(line);
    CFRelease(run);
    CFRelease(attrs);
    CFRelease(font);
    CFRelease(string);
    CGContextRelease(ctx);
    return ok;
}
