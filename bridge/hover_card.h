#pragma once

// Included in the icon worker's anonymous namespace, after Strip and MapPin.
// The card uses the same premultiplied surface and never takes input focus.
namespace hover_detail {
inline std::vector<WCHAR> text(const char* utf8) {
    if (!utf8 || !*utf8) return {0};
    int n = MultiByteToWideChar(CP_UTF8, 0, utf8, -1, nullptr, 0);
    if (n <= 1 || n > 8192) return {0};
    std::vector<WCHAR> result(n);
    if (!MultiByteToWideChar(CP_UTF8, 0, utf8, -1, result.data(), n)) return {0};
    return result;
}

inline void rounded(Gdiplus::GraphicsPath& path, float x, float y,
                    float w, float h, float radius) {
    const float d = radius * 2;
    path.AddArc(x, y, d, d, 180.f, 90.f);
    path.AddArc(x+w-d, y, d, d, 270.f, 90.f);
    path.AddArc(x+w-d, y+h-d, d, d, 0.f, 90.f);
    path.AddArc(x, y+h-d, d, d, 90.f, 90.f);
    path.CloseFigure();
}
}

inline bool drawHoverCard(uint32_t* pixels, int w, int h, Strip& strip,
                          const MapPin& pin, const char* title,
                          const char* category, const char* hint, int status) {
    using namespace Gdiplus;
    if (!pixels || w < h || h < 360 || !strip.ready()) return false;
    auto label = hover_detail::text(title);
    auto group = hover_detail::text(category);
    auto description = hover_detail::text(hint);
    if (!label.front()) return false;
    if (group.front()) CharUpperBuffW(group.data(), DWORD(group.size()-1));

    // Keep the panel inside the middle band between balances and controls.
    // Scale text with the native UI, allowing the width to contract on 1:1.
    const float s = h / 1080.f;
    const float width = std::min(434.f, w / (2*s) - 92.f);
    const float x = w / (2*s) + 66.f;
    constexpr float pad = 22.f;
    const float textWidth = width - 2*pad;
    const auto t = pin.tile;
    const bool icon = strip.valid(t);
    const float inset = icon ? 64.f : 0.f;
    Bitmap target(w,h,4*w,PixelFormat32bppPARGB,reinterpret_cast<BYTE*>(pixels));
    Graphics g(&target);
    if (g.GetLastStatus()!=Ok || g.ScaleTransform(s,s)!=Ok) return false;
    g.SetSmoothingMode(SmoothingModeAntiAlias);
    g.SetTextRenderingHint(TextRenderingHintAntiAliasGridFit);
    g.SetInterpolationMode(InterpolationModeHighQualityBicubic);
    Font headline(L"Segoe UI", 26.f, FontStyleBold, UnitPixel);
    Font captionFont(L"Segoe UI", 16.f, FontStyleBold, UnitPixel);
    Font body(L"Segoe UI", 20.f, FontStyleRegular, UnitPixel);
    Font state(L"Segoe UI", 18.f, FontStyleBold, UnitPixel);
    if (headline.GetLastStatus()!=Ok || body.GetLastStatus()!=Ok ||
        captionFont.GetLastStatus()!=Ok || state.GetLastStatus()!=Ok) return false;
    StringFormat format;
    format.SetFormatFlags(StringFormatFlagsLineLimit);
    format.SetTrimming(StringTrimmingEllipsisWord);
    auto height = [&](const WCHAR* value, Font& font, float lineWidth, float maximum) {
        if (!*value) return 0.f;
        RectF actual;
        g.MeasureString(value,-1,&font,RectF(0,0,lineWidth,1024.f),&format,&actual);
        return std::min(maximum,std::ceil(actual.Height)+3.f);
    };
    const float nameH = height(label.data(),headline,textWidth-inset,111.f);
    const float groupH = height(group.data(),captionFont,textWidth-inset,49.f);
    const float headH = std::max(54.f,nameH+groupH+3.f) + 2*pad;
    const bool known = status==0 || status==1;
    const float stateH = known ? 66.f : 0.f;
    const float hintH = height(description.data(),body,textWidth,
                               std::min(218.f,480.f-headH-stateH-62.f));
    const float bodyH = hintH>0 ? hintH+62.f : 0.f;
    const float total = headH+bodyH+stateH;
    const float y = 540.f-total/2;
    const float left = x+pad;
    const float bottom = y+total;
    SolidBrush white(Color(255,255,248,255)), yellow(Color(255,255,221,136));
    SolidBrush muted(Color(255,247,226,250)), rose(Color(255,255,175,206));
    SolidBrush shadow(Color(80,18,8,35));
    GraphicsPath outline, shade;
    hover_detail::rounded(shade,x-2,y+4,width+4,total+2,22);
    hover_detail::rounded(outline,x,y,width,total,20);
    g.FillPath(&shadow,&shade);
    LinearGradientBrush surface(PointF(x,y),PointF(x+width,bottom),
                                Color(255,132,72,129),Color(255,77,40,85));
    g.FillPath(&surface,&outline);
    PointF pointer[] = {{x+1,528.f},{x-13.f,540.f},{x+1,552.f}};
    g.FillPolygon(&surface,pointer,3);
    Pen edge(Color(80,255,213,243),1.f);
    g.DrawPath(&edge,&outline);
    if (icon) {
        const float iconY = y + (headH-50.f)/2;
        SolidBrush badge(Color(112,47,19,60));
        GraphicsPath square;
        hover_detail::rounded(square,left,iconY,50,50,13);
        g.FillPath(&badge,&square);
        strip.draw(g,RectF(left+5,iconY+5,40,40),t);
    }
    if (g.DrawString(label.data(),-1,&headline,RectF(left+inset,y+pad,
                     textWidth-inset,nameH),&format,&white)!=Ok) return false;
    if (groupH) g.DrawString(group.data(),-1,&captionFont,
        RectF(left+inset,y+pad+nameH+3,textWidth-inset,groupH),&format,&yellow);
    if (hintH) {
        const float sep = y+headH;
        g.DrawLine(&edge,left,sep,left+textWidth,sep);
        g.DrawString(L"LOCATION",-1,&captionFont,PointF(left,sep+14),&rose);
        g.DrawString(description.data(),-1,&body,
                     RectF(left,sep+41,textWidth,hintH),&format,&muted);
    }
    if (known) {
        const float cy = bottom-pad-22;
        GraphicsPath pill;
        hover_detail::rounded(pill,left,cy-22,textWidth,44,13);
        SolidBrush fill(status ? Color(255,255,196,217) : Color(235,111,63,113));
        SolidBrush ink(status ? Color(255,58,25,61) : Color(255,249,229,249));
        g.FillPath(&fill,&pill);
        Pen symbol(status ? Color(255,58,25,61) : Color(255,248,198,226),2.5f);
        if (status) {
            symbol.SetLineJoin(LineJoinRound);
            PointF check[] = {{left+15,cy},{left+21,cy+6},{left+32,cy-7}};
            g.DrawLines(&symbol,check,3);
        } else {
            g.DrawEllipse(&symbol,left+16,cy-7,14.f,14.f);
        }
        format.SetLineAlignment(StringAlignmentCenter);
        g.DrawString(status ? L"Completed" : L"Not collected",-1,&state,
                     RectF(left+41,cy-22,textWidth-51,44),&format,&ink);
    }
    g.Flush(FlushIntentionSync);
    return g.GetLastStatus()==Ok;
}
