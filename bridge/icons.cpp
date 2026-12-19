// Only the icon gutter and current page of map glyphs are composited.
// Native map, labels, navigation and explicit waypoints stay with the game.
#define WIN32_LEAN_AND_MEAN
#define NOMINMAX
#include <windows.h>
#include <objidl.h>
#include <gdiplus.h>
#include <shlwapi.h>
#include <cstdint>
#include <algorithm>
#include <cmath>
#include <cstring>
#include <memory>
#include <vector>
#include <unordered_map>
#include <atomic>
#include <mutex>
#include <d3d12.h>
#include <d3dcompiler.h>
#include <wrl/client.h>
#ifdef TEST_WARP
#include <dxgi1_4.h>
#include <thread>
#endif

namespace {
struct Tile { uint16_t x,y,w,h; };
extern "C" int collectors_tab_tile(Tile*);
constexpr int tabX=56,tabY=422;
struct MapPin {float x,y;Tile tile;unsigned selected,id;int status;};
static_assert(sizeof(MapPin)==28);
extern "C" int collectors_hover(unsigned id,const char** labels,int snap);
extern "C" unsigned collectors_options();
constexpr unsigned visible=15;
// The DLL stays loaded for the title lifetime. An auto-reset event coalesces
// multiple camera changes while the worker is busy painting a previous view.
HANDLE cameraChanged(){
    static HANDLE event=CreateEventW(nullptr,FALSE,FALSE,nullptr);
    return event;
}
extern "C" void collectors_camera_changed(){
    if(auto event=cameraChanged())SetEvent(event);
}
extern "C" int collectors_wake_test(){
    auto event=cameraChanged();
    if(!event)return 0;
    collectors_camera_changed();
    collectors_camera_changed();
    return WaitForSingleObject(event,0)==WAIT_OBJECT_0 && WaitForSingleObject(event,0)==WAIT_TIMEOUT;
}
struct Strip {
    ULONG_PTR token{};
    IStream* source{};
    Gdiplus::Bitmap* image{};
    HWND window{},owner{};
    POINT last{};
    int height{};
    unsigned count{},lastPhase{};
    Tile tiles[visible]{};
    Strip(const unsigned char* bytes, unsigned size) {
        Gdiplus::GdiplusStartupInput input;
        if(Gdiplus::GdiplusStartup(&token,&input,nullptr)!=Gdiplus::Ok)return;
        source=SHCreateMemStream(bytes,size);
        if(source)image=Gdiplus::Bitmap::FromStream(source);
    }
    Strip()=default;
    Strip(const Strip&)=delete;
    ~Strip(){
        if(window)DestroyWindow(window);
        if(token)delete image;
        if(source)source->Release();
        if(token)Gdiplus::GdiplusShutdown(token);
    }
    bool ready() const {return image && image->GetWidth() && image->GetHeight();}
    bool valid(Tile t) const {
        return t.w&&t.h&&(t.x&0x7fff)+t.w<=image->GetWidth()&&t.y+t.h<=image->GetHeight();
    }
    bool draw(Gdiplus::Graphics& g,const Gdiplus::RectF& dst,Tile t) const {
        using namespace Gdiplus;
        if(!valid(t))return false;
        if(!(t.x&0x8000))
            return g.DrawImage(image,dst,float(t.x),float(t.y),float(t.w),float(t.h),UnitPixel)==Ok;
        // Use the glyph's red channel as white intensity. Preserve its black
        // outline and original opacity, distinct from faded collected pins.
        ColorMatrix neutral={{{1,1,1,0,0},{0,0,0,0,0},{0,0,0,0,0},
                              {0,0,0,1,0},{0,0,0,0,1}}};
        ImageAttributes attrs;
        return attrs.SetColorMatrix(&neutral)==Ok&&
            g.DrawImage(image,dst,float(t.x&0x7fff),float(t.y),float(t.w),float(t.h),UnitPixel,&attrs)==Ok;
    }
    static int scale(int px,int h){return MulDiv(px,h,1080);}
    bool paint(const Tile* rows,unsigned n,int h,void* bits,int w,int bh,unsigned phase) {
        unsigned selected=phase>>8;
        phase&=255;
        if(!ready()||!bits||!rows||!n||n>visible||h<360||h>8640||selected>n||w!=scale(selected?380:32,h)||(bh!=scale(850,h)&&!(n==1&&!selected&&bh==w))||phase>=128)return false;
        float glyph=float(scale(32,h));
        Gdiplus::Bitmap target(w,bh,4*w,PixelFormat32bppPARGB,static_cast<BYTE*>(bits));
        Gdiplus::Graphics g(&target);
        g.Clear(Gdiplus::Color(0,0,0,0));
        g.SetInterpolationMode(Gdiplus::InterpolationModeHighQualityBicubic);
        g.SetPixelOffsetMode(Gdiplus::PixelOffsetModeHalf);
        for(unsigned i=0;i<n;++i){
            auto t=rows[i];
            if(!t.w && !t.h)continue; // text-only section
            const Gdiplus::RectF dst(0,float(bh==w?0:MulDiv(32+128*int(i)-int(phase),h,2160)),glyph,glyph);
            if(!draw(g,dst,t))return false;
            if(selected==i+1){
                float x=float(scale(480,h)-scale(116,h)),y=dst.Y+glyph/2,s=glyph/32;
                Gdiplus::PointF points[]={{x+s,y},{x+5.5f*s,y-4.5f*s},{x+13.5f*s,y-4.5f*s},
                    {x+13.5f*s,y+4.5f*s},{x+5.5f*s,y+4.5f*s}};
                Gdiplus::SolidBrush white(Gdiplus::Color(255,255,255,255));
                g.SetSmoothingMode(Gdiplus::SmoothingModeAntiAlias);
                g.FillPolygon(&white,points,5);
            }
        }
        g.Flush(Gdiplus::FlushIntentionSync);
        return true;
    }
    void hide(){
        if(window&&IsWindowVisible(window))ShowWindow(window,SW_HIDE);
        count=0;
    }
    void update(const Tile* rows,unsigned n,unsigned phase,bool tab=false) {

        HWND host=GetForegroundWindow();
        DWORD pid=0;
        GetWindowThreadProcessId(host,&pid);
        RECT client{}; POINT p{};
        if(!n||n>visible||!host||pid!=GetCurrentProcessId()||IsIconic(host)||
            !GetClientRect(host,&client)||!ClientToScreen(host,&p)||client.bottom<360||
            client.bottom>8640||client.right<client.bottom)return hide();
        if(owner!=host||!IsWindow(window)){
            if(window)DestroyWindow(window);
            owner=host;
            window=CreateWindowExW(WS_EX_TRANSPARENT|WS_EX_LAYERED|WS_EX_NOACTIVATE|WS_EX_TOOLWINDOW,
                L"STATIC",L"",WS_POPUP,0,0,0,0,owner,nullptr,GetModuleHandleW(nullptr),nullptr);
            count=0;
        }
        if(!window)return;
        int h=client.bottom;
        SIZE sz{scale((phase>>8)?380:32,h),scale(850,h)};
        p.x+=scale(116,h); p.y+=scale(110,h);
        if(tab){
            sz.cy=sz.cx;
            p.x+=scale(tabX,h)-sz.cx/2-scale(116,h);
            p.y+=scale(tabY,h)-sz.cy/2-scale(110,h);
        }
        if(lastPhase==phase&&height==h&&count==n&&!std::memcmp(tiles,rows,n*sizeof(Tile))){
            if(last.x==p.x&&last.y==p.y)return;
            if(SetWindowPos(window,nullptr,p.x,p.y,0,0,SWP_NOACTIVATE|SWP_NOZORDER|SWP_NOSIZE)){
                last=p;return;
            }
        }
        BITMAPINFO bi{};
        bi.bmiHeader.biSize=sizeof(BITMAPINFOHEADER);
        bi.bmiHeader.biWidth=sz.cx;bi.bmiHeader.biHeight=-sz.cy;
        bi.bmiHeader.biPlanes=1;bi.bmiHeader.biBitCount=32;
        void* bits=nullptr;
        HDC dc=CreateCompatibleDC(nullptr);
        HBITMAP bmp=CreateDIBSection(dc,&bi,DIB_RGB_COLORS,&bits,nullptr,0);
        bool shown=false;
        if(dc&&bmp&&paint(rows,n,h,bits,sz.cx,sz.cy,phase)){
            auto old=SelectObject(dc,bmp);
            POINT zero{}; BLENDFUNCTION blend{AC_SRC_OVER,0,255,AC_SRC_ALPHA};
            shown=!!UpdateLayeredWindow(window,nullptr,&p,&sz,dc,&zero,0,&blend,ULW_ALPHA);
            SelectObject(dc,old);
        }
        if(bmp)DeleteObject(bmp);
        if(dc)DeleteDC(dc);
        if(!shown)return hide();
        lastPhase=phase;last=p;height=h;count=n;
        std::memcpy(tiles,rows,n*sizeof(Tile));
        ShowWindow(window,SW_SHOWNOACTIVATE);
    }
};
// One click-through surface for the whole map. Cache the scaled atlas
// glyphs, and only upload a frame if visible pixel positions have changed.
#include "hover_card.h"
struct Stamp {int x,y,d; Tile tile;unsigned id;int status;};
constexpr int rightPrompt=-100;
static_assert(sizeof(Stamp)==28);
struct Reticle {
    unsigned candidate=UINT32_MAX,shown=UINT32_MAX;
    int ax{},ay{};
    ULONGLONG since{};
    bool update(const std::vector<Stamp>& stamps,int w,int h,ULONGLONG now){
        const Stamp* nearest=nullptr;
        const int radius=Strip::scale(21,h),release=Strip::scale(30,h);
        int best=radius*radius+1;
        for(const auto& a:stamps){
            int dx=a.x-w/2,dy=a.y-h/2;
            if(std::abs(dx)>release||std::abs(dy)>release)continue;
            int d=dx*dx+dy*dy;
            if(a.id==shown&&d<=release*release)return false;
            if(d<best){best=d;nearest=&a;}
        }
        shown=UINT32_MAX;
        if(!nearest){candidate=UINT32_MAX;return false;}
        const int drift=std::max(1,Strip::scale(3,h));
        if(candidate!=nearest->id||std::abs(nearest->x-ax)>drift||std::abs(nearest->y-ay)>drift){
            candidate=nearest->id;ax=nearest->x;ay=nearest->y;since=now;
        }
        if(now-since<120)return false;
        shown=candidate;
        return true;
    }
};
// The atlas lives in a separate layered window. Preserve native foreground
// pixels by punching alpha only at the HUD silhouettes. Sample foreground
// game client regions without CAPTUREBLT on the icon worker, and
// retain only the offsets to clear. No colour data is sent to the overlay.
struct HudMask {
    std::vector<int> holes;
    ULONGLONG sampleAfter{},lastView{};
    bool hadSidebar{};
    ULONGLONG nextPanel{};
    bool panelOpen{};
    int scale(int px,int h) const {return Strip::scale(px,h);}
    RECT hint{};
    ULONGLONG nextHint{},hintSeen{};
    void clear(){holes.clear();sampleAfter=lastView=nextHint=hintSeen=0;hint={};}
    void apply(uint32_t* dst) const {for(int i:holes)dst[i]=0;}
    static int light(uint32_t c){
        return int(((c>>16&255)*77+(c>>8&255)*150+(c&255)*29)>>8);
    }
    void detect(const uint32_t* src,int stride,int x0,int y0,int w,int h,
                int top,int bottom,bool money,std::vector<int>& out) const {
        const int edge=std::max(2,scale(6,h)),stroke=std::max(1,scale(2,h));
        const int xend=w-scale(money?70:72,h);
        std::vector<unsigned char> covered(size_t(stride)*(bottom-top+2*stroke));
        auto at=[&](int x,int y){return src[(y-y0)*stride+x-x0];};
        for(int y=top;y<bottom;++y){
            for(int x=x0;x<xend;++x){
                auto c=at(x,y);
                int l=light(c);
                int spread=std::max({int(c>>16&255),int(c>>8&255),int(c&255)})-
                           std::min({int(c>>16&255),int(c>>8&255),int(c&255)});
                if(spread>36||l<(money?180:66))continue;
                // White fill (grey for disabled controls) next to a dark
                // outline. Preserve the stroke and antialiased edge too.
                bool outlined=false;
                for(int d=1;d<=edge&&!outlined;++d){
                    outlined=(x-d>=x0&&light(at(x-d,y))<40)||
                             (x+d<xend&&light(at(x+d,y))<40)||
                             (y-d>=top&&light(at(x,y-d))<40)||
                             (y+d<bottom&&light(at(x,y+d))<40);
                }
                if(!outlined)continue;
                for(int dy=-stroke;dy<=stroke;++dy)
                    for(int dx=-stroke;dx<=stroke;++dx)
                        if(x+dx>=x0&&x+dx<w)
                            covered[(y+dy-top+stroke)*stride+x+dx-x0]=1;
            }
        }
        for(int y=top-stroke;y<bottom+stroke;++y)
            for(int x=x0;x<w;++x)if(covered[(y-top+stroke)*stride+x-x0])out.push_back(y*w+x);
    }
    void badges(int w,int h,std::vector<int>& out) const {
        int r=scale(19,h);
        for(int y:{scale(145,h),scale(181,h)}){
            for(int j=-r;j<=r;++j)for(int i=-r;i<=r;++i)
                if(i*i+j*j<=r*r)out.push_back((y+j)*w+w-scale(48,h)+i);
        }
    }
    // A flip-model client DC can be black. Read the visible game region
    // in physical screen coordinates, excluding layered windows. Never
    // sample outside the foreground client or retain the source pixels.
    static bool copyClient(HWND host,HDC dst,int y,int w,int h,int x0,int y0){
        POINT origin{};
        RECT area{};
        if(host!=GetForegroundWindow()||!ClientToScreen(host,&origin)||
           !GetClientRect(host,&area)||x0<0||y0<0||x0+w>area.right||y0+h>area.bottom)return false;
        HDC screen=GetDC(nullptr);
        if(!screen)return false;
        bool ok=BitBlt(dst,0,y,w,h,screen,origin.x+x0,origin.y+y0,SRCCOPY);
        ReleaseDC(nullptr,screen);
        return ok&&GetForegroundWindow()==host;
    }
    // The map's tutorial box is centered vertically beside the reticle.
    // Locate its lavender rule over a dark body. Sample a wide enough
    // stretch to tolerate several pins covering the rule on the first frame.
    RECT findHint(const uint32_t* p,int stride,int rows,int top,int w,int h) const {
        int body=scale(12,h);
        for(int y=0;y+body<rows;++y){
            int lavender=0,dark=0;
            for(int x=0;x<stride;x+=2){
                auto c=p[y*stride+x];
                int r=(c>>16)&255,g=(c>>8)&255,b=c&255;
                lavender+=b>=160 && r>=125 && b-r>=10 && r-g>=7 && g>=85;
                dark+=light(p[(y+body)*stride+x])<100;
            }
            if(lavender*5>=stride && dark*4>=stride){
                int edge=top+y-scale(2,h);
                return {w/2+scale(70,h),edge,std::min(w,w/2+scale(607,h)),h-edge};
            }
        }
        // The pawn tutorial has a white condensed title 28-53 px below
        // its top edge. Look for repeated bright strokes between dark bands
        // if display color conversion has washed out the purple accent.
        auto band=[&](int dy,int threshold,bool bright){
            int y=h/2+scale(dy,h)-top;
            if(y<0||y>=rows)return 0;
            int hits=0;
            for(int x=0;x<stride;++x){
                auto c=p[y*stride+x];
                hits+=bright ? std::min({(c>>16)&255u,(c>>8)&255u,c&255u})>=unsigned(threshold)
                             : light(c)<threshold;
            }
            return hits;
        };
        int lines=0;
        for(int dy:{-65,-60,-55,-50}) {
            int ink=band(dy,178,true);
            lines+=ink>stride/8 && ink<stride*2/3 && band(dy,112,false)>stride/4;
        }
        if(lines>=3 && band(-81,108,false)>stride*2/3 &&
           band(-33,108,false)>stride*2/3 && band(-11,175,true)>stride/20)
            return {w/2+scale(69,h),h/2-scale(98,h),std::min(w,w/2+scale(608,h)),h/2+scale(98,h)};
        return {};
    }
    bool refreshHint(HWND host,int w,int h){
        auto now=GetTickCount64();
        if(now<nextHint)return false;
        nextHint=now+100;
        int x=w/2+scale(90,h),top=h/2-scale(224,h);
        int sw=scale(192,h),sh=scale(224,h);
        BITMAPINFO bi{};
        bi.bmiHeader.biSize=sizeof(BITMAPINFOHEADER);
        bi.bmiHeader.biWidth=sw;bi.bmiHeader.biHeight=-sh;
        bi.bmiHeader.biPlanes=1;bi.bmiHeader.biBitCount=32;
        HDC dc=CreateCompatibleDC(nullptr);
        if(!dc)return false;
        void* raw=nullptr;
        auto bmp=CreateDIBSection(dc,&bi,DIB_RGB_COLORS,&raw,nullptr,0);
        auto old=bmp?SelectObject(dc,bmp):nullptr;
        bool changed=false;
        if(old && raw && copyClient(host,dc,0,sw,sh,x,top)){
            GdiFlush();
            RECT found=findHint(static_cast<uint32_t*>(raw),sw,sh,top,w,h);
            if(found.right)hintSeen=now;
            if(found.right || now-hintSeen>=180){
                changed=!EqualRect(&hint,&found);
                hint=found;
            }
        }
        if(old)SelectObject(dc,old);
        if(bmp)DeleteObject(bmp);
        DeleteDC(dc);
        return changed;
    }
    void clipHint(uint32_t* pixels,int w) const {
        for(int y=hint.top;y<hint.bottom;++y)
            std::fill(pixels+y*w+hint.left,pixels+y*w+hint.right,0u);
    }
    // The title can expand the category panel while focus is still on
    // the rail. Confirm the repeated white chevrons at native row spacing.
    bool panel(HWND host,int h) {
        auto now=GetTickCount64();
        if(now<nextPanel)return panelOpen;
        nextPanel=now+125;
        const int sw=scale(20,h),sh=scale(280,h);
        BITMAPINFO bi{};
        bi.bmiHeader.biSize=sizeof(BITMAPINFOHEADER);
        bi.bmiHeader.biWidth=sw;bi.bmiHeader.biHeight=-sh;
        bi.bmiHeader.biPlanes=1;bi.bmiHeader.biBitCount=32;
        void* raw=nullptr;
        HDC dc=CreateCompatibleDC(nullptr);
        if(!dc)return false;
        HBITMAP image=CreateDIBSection(dc,&bi,DIB_RGB_COLORS,&raw,nullptr,0);
        HGDIOBJ old=image?SelectObject(dc,image):nullptr;
        int hits=0;
        if(old&&raw&&copyClient(host,dc,0,sw,sh,scale(470,h),scale(130,h))){
            GdiFlush();
            auto* p=static_cast<uint32_t*>(raw);
            for(int i=0;i<5;++i){
                int white=0,dark=0;
                for(int y=scale(2+64*i,h);y<scale(22+64*i,h);++y)
                    for(int x=0;x<sw;++x){
                        int l=light(p[y*sw+x]);
                        white+=l>195;dark+=l<95;
                    }
                if(white>=std::max(2,sw*sw/25)&&dark>sw*sw/2)++hits;
            }
        }
        if(old)SelectObject(dc,old);
        if(image)DeleteObject(image);
        DeleteDC(dc);
        panelOpen=hits>=3;
        return panelOpen;
    }
    void buttons(int w,int h,std::vector<int>& out) const {
        int r=scale(16,h);
        for(int offset:{42,94,146,198,250})
            for(int j=-r;j<=r;++j)for(int i=-r;i<=r;++i)
                if(i*i+j*j<=r*r)out.push_back((h-scale(offset,h)+j)*w+w-scale(52,h)+i);
    }
    // Both renderers must keep the sampling bands clean before BitBlt.
    // Never feed the composited glyph edges back into text detection.
    void protect(int w,int h,bool sidebar,ULONGLONG tick){
        holes.clear();
        badges(w,h,holes);
        buttons(w,h,holes);
        auto band=[&](int cy,int radius,int right){
            for(int y=cy-scale(radius,h);y<cy+scale(radius,h);++y)
                for(int x=w-scale(300,h);x<w-scale(right,h);++x)
                    holes.push_back(y*w+x);
        };
        for(int line:{145,182})band(scale(line,h),17,70);
        for(int offset:{42,94,146,198,250})band(h-scale(offset,h),18,72);
        hadSidebar=sidebar;
        sampleAfter=tick+125;
    }
    bool refresh(HWND host,int w,int h,bool sidebar){
        const auto tick=GetTickCount64();
        const bool start=!lastView || tick-lastView>500 || sidebar!=hadSidebar;
        lastView=tick;
        if(start){protect(w,h,sidebar,tick);return true;}
        if(!sampleAfter || tick<sampleAfter)return false;
        sampleAfter=tick+250;
        const int sw=scale(300,h),x0=w-sw,top=scale(116,h),mid=scale(208,h);
        const int low=h-scale(276,h),sh=mid-top+h-low;
        std::vector<int> mask;
        bool valid=false;
        HDC src=GetDC(host);
        if(src){
            HDC dst=CreateCompatibleDC(src);
            BITMAPINFO bi{};
            bi.bmiHeader.biSize=sizeof(BITMAPINFOHEADER);
            bi.bmiHeader.biWidth=sw;bi.bmiHeader.biHeight=-sh;
            bi.bmiHeader.biPlanes=1;bi.bmiHeader.biBitCount=32;
            void* data=nullptr;
            HBITMAP image=dst?CreateDIBSection(dst,&bi,DIB_RGB_COLORS,&data,nullptr,0):nullptr;
            if(image&&data){
                HGDIOBJ old=SelectObject(dst,image);
                if(old){
                    bool a=copyClient(host,dst,0,sw,mid-top,x0,top);
                    bool b=copyClient(host,dst,mid-top,sw,h-low,x0,low);
                    GdiFlush();
                    auto* pixels=static_cast<uint32_t*>(data);
                    valid=a&&b;
                    if(a)for(int line:{145,182}){
                        int cy=scale(line,h);
                        auto before=mask.size();
                        detect(pixels,sw,x0,top,w,h,cy-scale(17,h),cy+scale(17,h),true,mask);
                        valid &= mask.size()-before>=size_t(scale(8,h)*scale(8,h));
                    }
                    if(b)for(int fromBottom:{42,94,146,198,250}){
                        int cy=h-scale(fromBottom,h);
                        auto before=mask.size();
                        detect(pixels+(mid-top)*sw,sw,x0,low,w,h,cy-scale(18,h),cy+scale(18,h),false,mask);
                        valid &= mask.size()-before>=size_t(scale(8,h)*scale(8,h));
                    }
                    SelectObject(dst,old);
                }
            }
            if(image)DeleteObject(image);
            if(dst)DeleteDC(dst);
            ReleaseDC(host,src);
        }
        if(!valid)return false;
        badges(w,h,mask);
        buttons(w,h,mask);
        sampleAfter=0;
        holes.swap(mask);
        return true;
    }
};
// The cursor is still ticking during the pause transition. Use the five
// stock slots above Collectors as a visibility cue, never our own pixels.
struct RailProbe {
    HDC dc{};
    HBITMAP image{};
    HGDIOBJ old{};
    void* bits{};
    int height{};
    bool shown{};
    ULONGLONG next{};
    void release(){
        if(dc && old)SelectObject(dc,old);
        if(image)DeleteObject(image);
        if(dc)DeleteDC(dc);
        dc=nullptr;image=nullptr;old=nullptr;bits=nullptr;height=0;
    }
    ~RailProbe(){release();}
    bool detect(const uint32_t* pixels,int stride,int h){
        int hits=0,lit=0;
        const int half=Strip::scale(16,h);
        for(int i=0;i<5;++i){
            int y=Strip::scale(142+56*i,h)-Strip::scale(126,h);
            int bright=0;
            for(int j=std::max(0,y-half);j<std::min(Strip::scale(256,h),y+half);++j){
                for(int x=0;x<stride;++x){
                    int l=HudMask::light(pixels[j*stride+x]);
                    bright+=l>=(shown?160:220);
                    lit+=l>8;
                }
            }
            hits+=bright>=std::max(1,stride*half/6);
        }
        // A black capture (exclusive fullscreen) gives no visibility signal.
        if(!lit)return shown=true;
        shown=hits>=3;
        return shown;
    }
    bool visibleNow(){
        auto now=GetTickCount64();
        if(now<next)return shown;
        next=now+32;
        HWND host=GetForegroundWindow();DWORD pid=0;RECT rect{};
        GetWindowThreadProcessId(host,&pid);
        if(!host||pid!=GetCurrentProcessId()||IsIconic(host)||!GetClientRect(host,&rect))
            return shown=false;
        int h=rect.bottom;
        if(h<360||h>8640)return shown=false;
        int sw=Strip::scale(32,h),sh=Strip::scale(256,h);
        if(h!=height){
            release();
            BITMAPINFO bi{};
            bi.bmiHeader.biSize=sizeof(BITMAPINFOHEADER);
            bi.bmiHeader.biWidth=sw;bi.bmiHeader.biHeight=-sh;
            bi.bmiHeader.biPlanes=1;bi.bmiHeader.biBitCount=32;
            dc=CreateCompatibleDC(nullptr);
            if(dc)image=CreateDIBSection(dc,&bi,DIB_RGB_COLORS,&bits,nullptr,0);
            if(image)old=SelectObject(dc,image);
            if(old)height=h;
        }
        if(!old||!bits||!HudMask::copyClient(host,dc,0,sw,sh,Strip::scale(40,h),Strip::scale(126,h)))
            return shown=true;
        GdiFlush();
        return detect(static_cast<const uint32_t*>(bits),sw,h);
    }
};
// Detect the atlas gold (#ffd464) once per cached glyph. Apply the same
// opacity to the whole sprite, including its black outline and soft edges.
bool goldGlyph(const uint32_t* pixels,unsigned stride,unsigned w,unsigned h){
    for(unsigned y=0;y<h;++y)for(unsigned x=0;x<w;++x){
        const auto c=pixels[y*stride+x];
        if((c>>24)>=248 && ((c>>16)&255)>=245 &&
           ((c>>8)&255)>=195 && ((c>>8)&255)<=224 && (c&255)<=115)return true;
    }
    return false;
}
struct Canvas {
    bool wasDirect{};
    Reticle reticle;
    unsigned displayed=UINT32_MAX;
    const char* labels[3]{};
    HudMask hud;
    HWND window{},owner{};
    HDC dc{};
    HBITMAP bmp{};
    HGDIOBJ old{};
    uint32_t* pixels{};
    int width{},height{};
    POINT last{};
    std::vector<Stamp> now,previous;
    std::vector<int> grid;
    std::unordered_map<uint64_t,std::vector<uint32_t>> cache;
    ~Canvas(){release();if(window)DestroyWindow(window);}
    void release(){
        if(dc&&old)SelectObject(dc,old);
        if(bmp)DeleteObject(bmp);
        if(dc)DeleteDC(dc);
        dc=nullptr;old=nullptr;bmp=nullptr;pixels=nullptr;
        previous.clear();cache.clear();hud.clear();
    }
    void hide(){
        if(window&&IsWindowVisible(window))ShowWindow(window,SW_HIDE);
        previous.clear();
        reticle={};displayed=UINT32_MAX;
    }
    bool allocate(int w,int h){
        if(pixels&&width==w&&height==h)return true;
        release();
        BITMAPINFO bi{};
        bi.bmiHeader.biSize=sizeof(BITMAPINFOHEADER);
        bi.bmiHeader.biWidth=w;bi.bmiHeader.biHeight=-h;
        bi.bmiHeader.biPlanes=1;bi.bmiHeader.biBitCount=32;
        dc=CreateCompatibleDC(nullptr);
        void* data=nullptr;
        if(dc)bmp=CreateDIBSection(dc,&bi,DIB_RGB_COLORS,&data,nullptr,0);
        if(!bmp||!data||!(old=SelectObject(dc,bmp)))return false;
        width=w;height=h;pixels=static_cast<uint32_t*>(data);return true;
    }
    void layout(const MapPin* pins,unsigned n,int w,int h,bool sidebar){
        now.clear();
        const int d=Strip::scale(32,h);
        const int cell=std::max(1,d*3/4);
        const int cols=w/cell+1,rows=h/cell+1;
        grid.assign(cols*rows,-1);
        // Keep the highlighted item, then one representative for nearly
        // coincident locations. Zooming separates them without moving pins.
        for(int pass=1;pass>=0;--pass)for(unsigned i=0;i<n;++i){
            const auto& pin=pins[i];
            if(int(pin.selected)!=pass)continue;
            const float px=pin.x*w,py=pin.y*h;
            int x=int(std::round(px)),y=int(std::round(py));
            int size=pass?Strip::scale(40,h):d;
            if(x-size/2<(sidebar?Strip::scale(512,h):Strip::scale(94,h))||
               y-size/2<(sidebar?0:Strip::scale(92,h))||
               x-size/2+size>w||y-size/2+size>h)continue;
            // Use the same subpixel space for binning and separation.
            // Rounding two positions first makes 23.6 px alternate 23/24.
            const int col=int(px/cell),row=int(py/cell);
            bool crowded=false;
            for(int r=std::max(0,row-1);r<=std::min(rows-1,row+1);++r)
                for(int c=std::max(0,col-1);c<=std::min(cols-1,col+1);++c){
                    int j=grid[r*cols+c];
                    if(j<0)continue;
                    const auto& a=pins[j];
                    if(std::abs(a.x*w-px)<cell && std::abs(a.y*h-py)<cell)crowded=true;
                }
            if(crowded)continue;
            grid[row*cols+col]=int(i);
            now.push_back({x,y,size,pin.tile,pin.id,pin.status});
        }
    }
    bool render(Strip& strip){
        std::memset(pixels,0,size_t(width)*height*4);
        for(auto it=now.rbegin();it!=now.rend();++it){
            auto& a=*it;
            auto& t=a.tile;
            uint64_t key=uint64_t(a.status==1)<<63|uint64_t(a.d)<<32|uint64_t(t.x)<<16|t.y;
            auto& img=cache[key];
            if(img.empty()){
                img.resize(a.d*a.d);
                if(!strip.paint(&t,1,MulDiv(a.d,1080,32),img.data(),a.d,a.d,0)){
                    img.clear();return false;
                }
                if(a.status==1){
                    const bool gold=goldGlyph(img.data(),a.d,a.d,a.d);
                    for(auto& c:img){
                        if(gold){
                            // Keep the fill gold on green terrain. Match the
                            // premultiplied tint in present.h (53% fill, 45% edge).
                            const unsigned neutral=((c>>16)&255)*8;
                            unsigned faded=(((c>>24)*45+neutral+50)/100)<<24;
                            for(int shift=0;shift<24;shift+=8)
                                faded|=((((c>>shift)&255)*45+neutral+50)/100)<<shift;
                            c=faded;
                            continue;
                        }
                        // Keep the original hue visible through the map. Fade
                        // the fill more than the rim, preserving premultiplied alpha.
                        const unsigned luma=HudMask::light(c);
                        const unsigned opacity=luma<48?68:52;
                        unsigned faded=((c>>24)*opacity/100)<<24;
                        for(int shift=0;shift<24;shift+=8){
                            unsigned channel=(c>>shift)&255;
                            faded|=((4*channel+luma)*opacity/500)<<shift;
                        }
                        c=faded;
                    }
                }
            }
            for(int y=0;y<a.d;++y){
                auto* dst=pixels+(a.y-a.d/2+y)*width+a.x-a.d/2;
                auto* src=img.data()+y*a.d;
                for(int x=0;x<a.d;++x){
                    auto color=src[x],alpha=color>>24;
                    if(!alpha)continue;
                    if(alpha==255||!dst[x]){dst[x]=color;continue;}
                    uint32_t back=dst[x],val=0;
                    for(int bit=0;bit<32;bit+=8)
                        val|=((((back>>bit)&255)*(255-alpha)+127)/255)<<bit;
                    dst[x]=color+val;
                }
            }
        }
        return true;
    }
    void update(Strip& strip,const MapPin* pins,unsigned n,bool sidebar);
};
#include "present.h"
#ifdef TEST_WARP
#include "present_test.h"
#endif
void Canvas::update(Strip& strip,const MapPin* pins,unsigned n,bool sidebar){
        HWND host=GetForegroundWindow();DWORD pid=0;
        GetWindowThreadProcessId(host,&pid);
        RECT client{};POINT p{};
        if(!n||!host||pid!=GetCurrentProcessId()||IsIconic(host)||
            !GetClientRect(host,&client)||!ClientToScreen(host,&p)||
            client.bottom<360||client.right<client.bottom||
            int64_t(client.right)*client.bottom>34000000)return hide();
        layout(pins,n,client.right,client.bottom,sidebar);
        if(now.empty())return hide();
        if(owner!=host||!IsWindow(window)){
            if(window)DestroyWindow(window);
            owner=host;
            window=CreateWindowExW(WS_EX_TRANSPARENT|WS_EX_LAYERED|WS_EX_NOACTIVATE|WS_EX_TOOLWINDOW,
                L"STATIC",L"",WS_POPUP,0,0,0,0,owner,nullptr,GetModuleHandleW(nullptr),nullptr);
            previous.clear();
        }
        if(!window||!allocate(client.right,client.bottom))return hide();
        const unsigned options=collectors_options();
        const bool cards=options&64, snap=options&128;
        if(!cards&&!snap)reticle={};
        else if(reticle.update(now,width,height,GetTickCount64()) &&
           !collectors_hover(reticle.shown,labels,int(snap)))reticle={};
        const unsigned card=cards?reticle.shown:UINT32_MAX;
        const bool changed=hud.refresh(host,width,height,sidebar);
        const bool hintChanged=hud.refreshHint(host,width,height);
        bool direct=publishHud(width,height,sidebar,hud,changed);
        bool switched=direct!=wasDirect;
        wasDirect=direct;
        if(direct&&card==UINT32_MAX){
            if(IsWindowVisible(window))ShowWindow(window,SW_HIDE);
            previous.clear();displayed=UINT32_MAX;
            return;
        }
        if(!switched&&!changed&&!hintChanged&&displayed==card&&last.x==p.x&&last.y==p.y&&now.size()==previous.size()&&
           !std::memcmp(now.data(),previous.data(),now.size()*sizeof(Stamp)))return;
        if(direct)std::memset(pixels,0,size_t(width)*height*4);
        else if(!render(strip))return hide();
        if(!direct)hud.clipHint(pixels,width);
        if(card!=UINT32_MAX)for(unsigned i=0;i<n;++i){
            if(pins[i].id==reticle.shown){
                drawHoverCard(pixels,width,height,strip,pins[i],labels[0],labels[1],labels[2],std::min(1,pins[i].status));
                break;
            }
        }
        hud.apply(pixels);
        SIZE sz{width,height};POINT zero{};BLENDFUNCTION blend{AC_SRC_OVER,0,255,AC_SRC_ALPHA};
        if(!UpdateLayeredWindow(window,nullptr,&p,&sz,dc,&zero,0,&blend,ULW_ALPHA))return hide();
        previous.swap(now);last=p;displayed=card;
        if(!IsWindowVisible(window))ShowWindow(window,SW_SHOWNOACTIVATE);
}
#include "minimap.h"
}
extern "C" int collectors_paint_test(const unsigned char* png,unsigned bytes,const Tile* rows,unsigned n,int h,void* dst,int w,int bh,unsigned phase) {
    Strip strip(png,bytes);
    return strip.paint(rows,n,h,dst,w,bh,phase);
}
extern "C" unsigned collectors_icon_snapshot(Tile*,unsigned,unsigned*);
extern "C" unsigned collectors_map_icons(MapPin*,unsigned);
extern "C" int collectors_icons(const unsigned char* png,unsigned bytes) {
    SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
    Strip strip(png,bytes);
    if(!strip.ready())return 0;
    Strip tab;
    tab.image=strip.image; // Borrowed until strip destruction, no separate GDI+ token.
    Tile rows[visible]{};
    prepareAtlas(strip);
    Canvas map;
    Minimap mini;
    RailProbe rail;
    HANDLE changed=cameraChanged();
    std::vector<MapPin> pins(16384);
    for(;;){
        MSG msg;
        while(PeekMessageW(&msg,nullptr,0,0,PM_REMOVE))DispatchMessageW(&msg);
        unsigned phase=0;
        unsigned n=collectors_icon_snapshot(rows,visible,&phase);
        if(!n){overlayState().published.store(0);return 1;}
        bool sidebar=n!=UINT32_MAX;
        auto& state=overlayState();
        Tile chest{};
        bool showTab=collectors_tab_tile(&chest)!=0;
        bool hidden=(showTab||sidebar)&&!rail.visibleNow();
        if(hidden){
            state.published.store(0);
            n=UINT32_MAX;
            showTab=false;
            sidebar=false;
        }
        // UINT32_MAX means the native map camera is unavailable (normal
        // gameplay). Keep the worker alive for minimap-only mode instead of
        // treating that sentinel as a corrupt pin count and terminating it.
        const bool minimapOnly=n==UINT32_MAX&&(collectors_options()&256)!=0;
        const unsigned queried=hidden||minimapOnly?0:collectors_map_icons(pins.data(),unsigned(pins.size()));
        if(queried!=UINT32_MAX&&queried>pins.size())return 0;
        const unsigned total=queried==UINT32_MAX?0:queried;
        if(!minimapOnly&&!sidebar&&total){
            HWND host=GetForegroundWindow();DWORD pid=0;RECT rect{};
            GetWindowThreadProcessId(host,&pid);
            if(host&&pid==GetCurrentProcessId()&&GetClientRect(host,&rect)&&
               rect.bottom>=360&&rect.bottom<=8640)sidebar=map.hud.panel(host,rect.bottom);
        }
        if(total || n!=UINT32_MAX || showTab){
            publishView(state,rows,n,phase,sidebar,chest);
            collectors_render_status(int(directActive(state)));
        }else{
            state.published.store(0);
            std::lock_guard lock(state.guard);
            state.rows.count=0;
            state.rows.tab={};
            state.sidebar=sidebar;
        }
        if(n!=UINT32_MAX && !directActive(state))strip.update(rows,n,phase);else strip.hide();
        // Only a frame that actually drew the chest can take over its window.
        if(showTab && !tabActive(state))tab.update(&chest,1,0,true);else tab.hide();
        map.update(strip,pins.data(),total,sidebar);
        mini.update(strip,!sidebar && !total);
        // Timeout only services hover dwell, progress, gameplay and stale-view
        // expiry when stationary. Never queue a backlog of old camera poses.
        auto wake=MsgWaitForMultipleObjectsEx(changed?1:0,changed?&changed:nullptr,33,QS_ALLINPUT,MWMO_INPUTAVAILABLE);
        // A pan across empty terrain must still advance the Present queue.
        // Only renew an existing view on camera events, never idle timeouts.
        if(changed && wake==WAIT_OBJECT_0 && map.wasDirect && map.owner==GetForegroundWindow())
            overlayState().published.store(GetTickCount64());
    }
}

extern "C" int collectors_canvas_test(const unsigned char* png,unsigned bytes,const MapPin* pins,unsigned n,int w,int h){
    Strip strip(png,bytes);
    Canvas map;
    if(!strip.ready()||!map.allocate(w,h))return -1;
    map.layout(pins,n,w,h,true);
    if(!map.render(strip))return -2;
    for(const auto& a:map.now){
        bool opaque=false;
        for(int dy=0;dy<a.d;++dy)for(int dx=0;dx<a.d;++dx)
            opaque|=map.pixels[(a.y-a.d/2+dy)*w+a.x-a.d/2+dx]>>24>200;
        if(!opaque)return -3;
    }
    return int(map.now.size());
}

extern "C" int collectors_hud_test(int w,int h){
    HudMask hud;
    {
        RailProbe probe;
        int sw=hud.scale(32,h),sh=hud.scale(256,h);
        std::vector<uint32_t> sample(sw*sh);
        auto replay=[&](unsigned level,int slots){
            std::fill(sample.begin(),sample.end(),0x202020u);
            for(int i=0;i<slots;i++){
                int y=hud.scale(142+56*i,h)-hud.scale(126,h);
                for(int j=y-sw/4;j<y+sw/4;++j)
                    for(int x=sw/4;x<3*sw/4;++x)sample[j*sw+x]=level*0x010101u;
            }
            return probe.detect(sample.data(),sw,h);
        };
        if(replay(115,5)||replay(190,4)||!replay(249,4)||!replay(179,3)||
           replay(127,5)||replay(249,2)||!replay(249,5))return -14;
    }
    {
        int sw=hud.scale(192,h),sh=hud.scale(224,h),top=h/2-hud.scale(224,h);
        std::vector<uint32_t> sample(sw*sh,0xff292936);
        if(hud.findHint(sample.data(),sw,sh,top,w,h).right)return -11;
        for(int dy:{-65,-60,-55,-50,-11}){
            int y=h/2+hud.scale(dy,h)-top;
            for(int x=0;x<sw;x+=3)sample[y*sw+x]=0xffededed;
        }
        if(!hud.findHint(sample.data(),sw,sh,top,w,h).right)return -13;
        std::fill(sample.begin(),sample.end(),0xff292936);
        int rule=h/2-hud.scale(96,h)-top;
        for(int y=rule;y<rule+hud.scale(4,h);++y)
            for(int x=sw/4;x<sw;++x)sample[y*sw+x]=0xffc7a2fa;
        hud.hint=hud.findHint(sample.data(),sw,sh,top,w,h);
        std::vector<uint32_t> pins(w*h,0xffffd464);
        hud.clipHint(pins.data(),w);
        int center=w*h/2+w/2;
        if(pins[center+hud.scale(340,h)] || !pins[center+hud.scale(65,h)] ||
           !pins[center+hud.scale(610,h)] || !pins[center+hud.scale(340,h)+w*hud.scale(102,h)])return -12;
        hud.clear();
    }
    hud.protect(w,h,true,1000);
    if(hud.sampleAfter!=1125)return -5;
    std::vector<uint32_t> frame(size_t(w)*h,0xff152035);
    const int stride0=Strip::scale(300,h);
    const int x=w-Strip::scale(235,h), y=h-Strip::scale(198,h);
    const int r=Strip::scale(10,h);
    // A white collector sprite beside 2D VIEW is itself an outlined
    // shape. Replay the sampling pass with the guard in place.
    for(int j=-r;j<=r;++j)for(int i=-r;i<=r;++i)
        frame[(y+j)*w+x+i]=(std::abs(i)==r||std::abs(j)==r)?0xff000000:0xffffffff;
    std::vector<int> falseText;
    auto sample=[&]{
        falseText.clear();
        hud.detect(frame.data()+w-stride0,w,w-stride0,0,w,h,
            y-Strip::scale(18,h),y+Strip::scale(18,h),false,falseText);
    };
    sample();
    if(falseText.empty())return -6;
    for(int i:hud.holes)frame[i]=0xff152035;
    sample();
    if(!falseText.empty())return -7;
    hud.apply(frame.data());
    if(frame[y*w+w-Strip::scale(52,h)] || !frame[(y+Strip::scale(26,h))*w+x])return -8;
    hud.sampleAfter=0;
    hud.lastView=GetTickCount64();
    if(hud.refresh(nullptr,w,h,true) || hud.sampleAfter)return -9;
    if(!hud.refresh(nullptr,w,h,false) || !hud.sampleAfter)return -10;
    hud.clear();
    const int stride=Strip::scale(300,h), x0=w-stride;
    for(bool money:{true,false}){
        const int cy=money?Strip::scale(145,h):h-Strip::scale(94,h);
        const int cx=w-Strip::scale(134,h), radius=Strip::scale(16,h);
        const int top=cy-radius,bottom=cy+radius;
        std::vector<uint32_t> sample(stride*2*radius,0x679e83);
        std::vector<int> mask;
        hud.detect(sample.data(),stride,x0,top,w,h,top,bottom,money,mask);
        if(!mask.empty())return -1;
        // A white vertical stroke with a black border across a map pin.
        int stroke=std::max(1,Strip::scale(2,h));
        for(int y=top;y<bottom;++y)for(int dx=-2*stroke;dx<=2*stroke;++dx)
            sample[(y-top)*stride+cx+dx-x0]=std::abs(dx)<=stroke?0xffffff:0;
        hud.detect(sample.data(),stride,x0,top,w,h,top,bottom,money,mask);
        if(money)hud.badges(w,h,mask);
        std::vector<uint32_t> dst(size_t(w)*h,0xffeeee00);
        hud.holes.swap(mask);hud.apply(dst.data());
        if(dst[cy*w+cx]||dst[cy*w+cx+2*stroke])return -2;
        if(!dst[cy*w+cx-radius/2]||!dst[cy*w+cx+radius/2])return -3;
        if(money){
            int badge=cy*w+w-Strip::scale(48,h);
            if(dst[badge]||!dst[badge-Strip::scale(23,h)])return -4;
        }
    }
    return 1;
}

// Off-screen tests run without a game, HWND or script API.
extern "C" int collectors_hover_test(const unsigned char* png,unsigned bytes,MapPin pin,
                                   const char** text,uint32_t* dst,int w,int h){
    Strip strip(png,bytes);
    Canvas map;
    if(!strip.ready()||!map.allocate(w,h))return -1;
    pin.x=pin.y=0.5f;
    map.layout(&pin,1,w,h,true);
    if(map.now.size()!=1||!map.render(strip))return -2;
    auto& a=map.now.front();
    Reticle hit;
    if(hit.update(map.now,w,h,0))return -3;
    a.x+=Strip::scale(10,h);
    if(hit.update(map.now,w,h,119)||hit.update(map.now,w,h,122))return -4;
    if(!hit.update(map.now,w,h,240)||hit.shown!=pin.id)return -5;
    a.x=w/2;
    if(hit.update(map.now,w,h,500)||hit.shown!=pin.id)return -6;
    a.x+=Strip::scale(35,h);
    if(hit.update(map.now,w,h,600)||hit.shown!=UINT32_MAX)return -7;
    if(!drawHoverCard(map.pixels,w,h,strip,pin,text[0],text[1],text[2],pin.status))return -8;
    std::memcpy(dst,map.pixels,size_t(w)*h*4);
    return 1;
}
