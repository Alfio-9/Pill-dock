//! Shared Direct2D / DirectWrite UI primitives for PillDock panels, popups, and widgets.
//! New popups and overlays can reuse these helpers for consistent Liquid Glass / Gradient chrome.

#![allow(dead_code)]

use crate::core::config::BackgroundStyle;
use windows::core::w;
use windows::Win32::Graphics::Direct2D::Common::{
    D2D1_COLOR_F, D2D1_GRADIENT_STOP, D2D_POINT_2F, D2D_RECT_F,
};
use windows::Win32::Graphics::Direct2D::{
    ID2D1DCRenderTarget, D2D1_EXTEND_MODE_CLAMP, D2D1_GAMMA_2_2,
    D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES, D2D1_ROUNDED_RECT,
};
use windows::Win32::Graphics::DirectWrite::{
    IDWriteFactory, IDWriteTextFormat, DWRITE_FONT_STRETCH_NORMAL, DWRITE_FONT_STYLE_NORMAL,
    DWRITE_FONT_WEIGHT, DWRITE_PARAGRAPH_ALIGNMENT, DWRITE_TEXT_ALIGNMENT,
    DWRITE_WORD_WRAPPING_NO_WRAP,
};

/// Draws a themed PillDock glass/liquid panel with optional left-to-right gradient and specular rim.
pub unsafe fn draw_glass_panel(
    rt: &ID2D1DCRenderTarget,
    rect: D2D_RECT_F,
    radius: f32,
    bg_style: BackgroundStyle,
    bg_style_end: Option<BackgroundStyle>,
    opacity: f32,
) {
    let rr = D2D1_ROUNDED_RECT {
        rect,
        radiusX: radius,
        radiusY: radius,
    };
    let (top_c, mid_c, bot_c, border_c, _sheen_c, is_liquid, is_horiz) =
        bg_style.resolved_gradient(bg_style_end, opacity);

    let stops = [
        D2D1_GRADIENT_STOP {
            position: 0.0,
            color: D2D1_COLOR_F {
                r: top_c[0],
                g: top_c[1],
                b: top_c[2],
                a: top_c[3],
            },
        },
        D2D1_GRADIENT_STOP {
            position: 0.5,
            color: D2D1_COLOR_F {
                r: mid_c[0],
                g: mid_c[1],
                b: mid_c[2],
                a: mid_c[3],
            },
        },
        D2D1_GRADIENT_STOP {
            position: 1.0,
            color: D2D1_COLOR_F {
                r: bot_c[0],
                g: bot_c[1],
                b: bot_c[2],
                a: bot_c[3],
            },
        },
    ];
    let (start, end) = if is_horiz {
        (
            D2D_POINT_2F {
                x: rect.left,
                y: rect.top,
            },
            D2D_POINT_2F {
                x: rect.right,
                y: rect.bottom,
            },
        )
    } else {
        (
            D2D_POINT_2F {
                x: rect.left,
                y: rect.top,
            },
            D2D_POINT_2F {
                x: rect.left,
                y: rect.bottom,
            },
        )
    };
    if let Ok(sc) = rt.CreateGradientStopCollection(&stops, D2D1_GAMMA_2_2, D2D1_EXTEND_MODE_CLAMP)
    {
        if let Ok(br) = rt.CreateLinearGradientBrush(
            &D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES {
                startPoint: start,
                endPoint: end,
            },
            None,
            &sc,
        ) {
            rt.FillRoundedRectangle(&rr, &br);
        }
    }

    // Subtle top sheen
    let sheen_a = if is_liquid { 0.18 } else { 0.08 };
    if sheen_a > 0.01 {
        let sheen_stops = [
            D2D1_GRADIENT_STOP {
                position: 0.0,
                color: D2D1_COLOR_F {
                    r: 1.0,
                    g: 1.0,
                    b: 1.0,
                    a: sheen_a,
                },
            },
            D2D1_GRADIENT_STOP {
                position: 0.45,
                color: D2D1_COLOR_F {
                    r: 1.0,
                    g: 1.0,
                    b: 1.0,
                    a: 0.0,
                },
            },
        ];
        if let Ok(sc) =
            rt.CreateGradientStopCollection(&sheen_stops, D2D1_GAMMA_2_2, D2D1_EXTEND_MODE_CLAMP)
        {
            if let Ok(br) = rt.CreateLinearGradientBrush(
                &D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES {
                    startPoint: D2D_POINT_2F {
                        x: rect.left,
                        y: rect.top,
                    },
                    endPoint: D2D_POINT_2F {
                        x: rect.left,
                        y: rect.bottom,
                    },
                },
                None,
                &sc,
            ) {
                rt.FillRoundedRectangle(&rr, &br);
            }
        }
    }

    // Outer glass rim
    if let Ok(rim) = rt.CreateSolidColorBrush(
        &D2D1_COLOR_F {
            r: border_c[0],
            g: border_c[1],
            b: border_c[2],
            a: border_c[3],
        },
        None,
    ) {
        rt.DrawRoundedRectangle(&rr, &rim, 1.0, None);
    }
}

/// Creates a standard Segoe UI Variable Text format with no wrapping.
pub unsafe fn make_text_format(
    dwrite: &IDWriteFactory,
    size: f32,
    weight: DWRITE_FONT_WEIGHT,
    align: DWRITE_TEXT_ALIGNMENT,
    valign: DWRITE_PARAGRAPH_ALIGNMENT,
) -> windows::core::Result<IDWriteTextFormat> {
    let f = dwrite.CreateTextFormat(
        w!("Segoe UI Variable Text"),
        None,
        weight,
        DWRITE_FONT_STYLE_NORMAL,
        DWRITE_FONT_STRETCH_NORMAL,
        size,
        w!("it-IT"),
    )?;
    let _ = f.SetTextAlignment(align);
    let _ = f.SetParagraphAlignment(valign);
    let _ = f.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP);
    Ok(f)
}
