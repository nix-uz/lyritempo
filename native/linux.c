#include <pango/pangocairo.h>

// Draw one shaped run into a zeroed, top-down 8-bit coverage mask.
int lyri_raster(const char *text, unsigned char *pixels, int width, int height, int *baseline) {
    cairo_surface_t *image = cairo_image_surface_create_for_data(
        pixels, CAIRO_FORMAT_A8, width, height, width);
    cairo_t *context = cairo_create(image);
    PangoLayout *layout = pango_cairo_create_layout(context);
    PangoFontDescription *font = pango_font_description_from_string("Sans Medium 64px");
    pango_layout_set_font_description(layout, font);
    pango_layout_set_text(layout, text, -1);
    PangoRectangle ink;
    pango_layout_get_pixel_extents(layout, &ink, NULL);
    int ok = !pango_layout_get_unknown_glyphs_count(layout)
          && ink.width < width && ink.height < height;
    if (ok) {
        *baseline = 1 - ink.y + PANGO_PIXELS(pango_layout_get_baseline(layout));
        cairo_move_to(context, 1 - ink.x, 1 - ink.y);
        pango_cairo_show_layout(context, layout);
        cairo_surface_flush(image);
        ok = cairo_status(context) == CAIRO_STATUS_SUCCESS;
    }
    pango_font_description_free(font);
    g_object_unref(layout);
    cairo_destroy(context);
    cairo_surface_destroy(image);
    return ok;
}
