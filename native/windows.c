#define WIN32_LEAN_AND_MEAN
#include <windows.h>
#include <usp10.h>

int lyri_raster(const char *text, unsigned char *pixels, int width, int height, int *baseline) {
    // Input is limited to 1024 UTF-8 bytes by the Rust caller.
    WCHAR word[1025];
    int count = MultiByteToWideChar(CP_UTF8, MB_ERR_INVALID_CHARS, text, -1, word, 1025) - 1;
    if (count <= 0) return 0;

    HDC dc = CreateCompatibleDC(NULL);
    if (!dc) return 0;
    BITMAPINFO info = {0};
    info.bmiHeader.biSize = sizeof(BITMAPINFOHEADER);
    info.bmiHeader.biWidth = width;
    info.bmiHeader.biHeight = -height;
    info.bmiHeader.biPlanes = 1;
    info.bmiHeader.biBitCount = 32;
    void *bits = NULL;
    HBITMAP image = CreateDIBSection(dc, &info, DIB_RGB_COLORS, &bits, NULL, 0);
    HFONT font = CreateFontW(-64, 0, 0, 0, FW_MEDIUM, FALSE, FALSE, FALSE,
        DEFAULT_CHARSET, OUT_DEFAULT_PRECIS, CLIP_DEFAULT_PRECIS,
        ANTIALIASED_QUALITY, DEFAULT_PITCH, L"Segoe UI");
    int ok = 0;
    if (image && font && bits) {
        HGDIOBJ old_image = SelectObject(dc, image);
        HGDIOBJ old_font = SelectObject(dc, font);
        ZeroMemory(bits, (size_t)width * height * 4);
        SetTextColor(dc, RGB(255, 255, 255));
        SetBkMode(dc, TRANSPARENT);
        SCRIPT_STRING_ANALYSIS run = NULL;
        HRESULT hr = ScriptStringAnalyse(dc, word, count, count * 2 + 16, -1,
            SSA_GLYPHS | SSA_FALLBACK | SSA_LINK, 0, NULL, NULL, NULL, NULL, NULL, &run);
        if (SUCCEEDED(hr)) {
            const SIZE *size = ScriptString_pSize(run);
            TEXTMETRICW metrics;
            if (size && GetTextMetricsW(dc, &metrics) && size->cx + 64 <= width && size->cy + 32 <= height
                && SUCCEEDED(ScriptStringOut(run, 32, 16, 0, NULL, 0, 0, FALSE))) {
                *baseline = 16 + metrics.tmAscent;
                GdiFlush();
                for (int i = 0; i < width * height; ++i)
                    pixels[i] = ((unsigned char *)bits)[4 * i + 1];
                ok = 1;
            }
            ScriptStringFree(&run);
        }
        SelectObject(dc, old_font);
        SelectObject(dc, old_image);
    }
    if (font) DeleteObject(font);
    if (image) DeleteObject(image);
    DeleteDC(dc);
    return ok;
}
