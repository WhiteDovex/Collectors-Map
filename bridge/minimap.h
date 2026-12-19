// Included after Canvas in icons.cpp. Keep gameplay in a small independent
// surface so it never runs pause-map hover, selection or waypoint logic.
extern "C" int collectors_minimap_enabled();
extern "C" int collectors_minimap_pose(float*,float*,float*);
extern "C" unsigned collectors_nearby(float,float,float,MapPin*,unsigned);

struct Minimap {
    Canvas layer;
    static constexpr unsigned limit=96;
    static constexpr unsigned visibleLimit=20;
    MapPin pins[limit]{};

    // Default 1080p safe zone and on-foot radar proportions. SHVI has no
    // verified live zoom or safe-zone query for this game profile. Keep the
    // estimated world scale local to the HUD, never change location data.
    static constexpr float halfSpan=220.f;
    void layout(unsigned count,int h,float x,float y,float yaw){
        auto& dst=layer.now;
        dst.clear();
        const int d=std::max(6,Strip::scale(18,h));
        // The native player arrow sits well below the geometric center of
        // the radar panel (about 5/6 down this taller backing surface).
        const int cx=layer.width/2,cy=layer.height*5/6;
        const float angle=yaw;
        const float c=std::cos(angle)*cx/halfSpan,s=std::sin(angle)*cx/halfSpan;
        for(unsigned i=0;i<count;++i){
            if(dst.size()>=visibleLimit)break;
            const auto& pin=pins[i];
            float dx=pin.x-x,dy=pin.y-y;
            if(!(dx*dx+dy*dy<=halfSpan*halfSpan))continue;
            // Heading zero faces north. Positive yaw turns towards west.
            int u=int(std::round(c*dx+s*dy)),v=int(std::round(s*dx-c*dy));
            // Never drop a pin as it reaches the player: that made a nearby
            // pickup disappear before the player could reach it. Keep the
            // final few pixels legible while preserving its on-site meaning;
            // at exactly the same coordinate, nudge it only slightly north.
            const float distance=std::hypot(float(u),float(v));
            const float nearRadius=float(std::max(3,d/3));
            if(distance<nearRadius){
                if(distance<0.5f){u=0;v=-int(nearRadius);}
                else{
                    u=int(std::round(float(u)*nearRadius/distance));
                    v=int(std::round(float(v)*nearRadius/distance));
                }
            }
            int px=cx+u,py=cy+v;
            if(px<d||py<d||px>=layer.width-d||py>=layer.height-d)continue;
            if(std::any_of(dst.begin(),dst.end(),[&](const Stamp& a){
                return std::abs(a.x-px)<d*3/4&&std::abs(a.y-py)<d*3/4;
            }))continue;
            dst.push_back({px,py,d,pin.tile,pin.id,pin.status});
        }
    }
    void update(Strip& strip,bool gameplay){
        auto& a=layer;
        float x,y,yaw;
        if(!gameplay||!collectors_minimap_enabled()||
           !collectors_minimap_pose(&x,&y,&yaw))return a.hide();
        HWND host=GetForegroundWindow();
        DWORD pid=0;RECT client{};POINT origin{};
        GetWindowThreadProcessId(host,&pid);
        if(!host||pid!=GetCurrentProcessId()||IsIconic(host)||
           !GetClientRect(host,&client)||!ClientToScreen(host,&origin)||
           client.bottom<360||client.bottom>8640||client.right<client.bottom)return a.hide();
        unsigned count=collectors_nearby(x,y,halfSpan,pins,limit);
        if(!count||count>limit)return a.hide();
        int h=client.bottom;
        if(!a.allocate(Strip::scale(300,h),Strip::scale(203,h)))return a.hide();
        layout(count,h,x,y,yaw);
        if(a.now.empty())return a.hide();
        origin.x+=Strip::scale(33,h);
        origin.y+=h-Strip::scale(32,h)-a.height;
        if(a.owner!=host||!IsWindow(a.window)){
            if(a.window)DestroyWindow(a.window);
            a.owner=host;
            a.window=CreateWindowExW(WS_EX_TRANSPARENT|WS_EX_LAYERED|WS_EX_NOACTIVATE|WS_EX_TOOLWINDOW,
                L"STATIC",L"",WS_POPUP,0,0,0,0,host,nullptr,GetModuleHandleW(nullptr),nullptr);
            a.previous.clear();
        }
        if(!a.window)return a.hide();
        if(a.last.x==origin.x&&a.last.y==origin.y&&a.previous.size()==a.now.size()&&
           !std::memcmp(a.previous.data(),a.now.data(),a.now.size()*sizeof(Stamp)))return;
        if(!a.render(strip))return a.hide();
        SIZE sz{a.width,a.height};POINT zero{};
        BLENDFUNCTION blend{AC_SRC_OVER,0,255,AC_SRC_ALPHA};
        if(!UpdateLayeredWindow(a.window,nullptr,&origin,&sz,a.dc,&zero,0,&blend,ULW_ALPHA))
            return a.hide();
        a.previous.swap(a.now);a.last=origin;
        if(!IsWindowVisible(a.window))ShowWindow(a.window,SW_SHOWNOACTIVATE);
    }
};

// Off-screen, no native dispatcher required. Exercise north, west, east,
// rear clipping, close-range pin retention and duplicate suppression.
extern "C" int collectors_minimap_test(){
    Minimap m;
    for(int h:{720,1080,2160}){
        if(!m.layer.allocate(Strip::scale(300,h),Strip::scale(203,h)))return -1;
        const int cx=m.layer.width/2,cy=m.layer.height*5/6;
        m.pins[0]={100,250,{},0,7,1};
        m.pins[1]={101,250,{},0,8,0};
        m.pins[2]={100,200,{},0,9,0};
        m.pins[3]={100,140,{},0,10,0};
        m.pins[4]={100,400,{},0,11,0};
        m.layout(5,h,100,200,0);
        auto& stamps=m.layer.now;
        if(stamps.size()!=1||stamps[0].id!=7||stamps[0].status!=1||
           stamps[0].x!=cx||stamps[0].y!=cy-cx/2)return -2;
        m.pins[0]={100,200,{},0,9,0};
        m.layout(1,h,100,200,0);
        if(stamps.size()!=1||stamps[0].id!=9||stamps[0].x!=cx||
           stamps[0].y!=cy-std::max(3,std::max(6,Strip::scale(18,h))/3))return -5;
        m.pins[0]={100,250,{},0,7,1};
        m.layout(1,h,100,200,90);
        if(stamps.size()!=1||stamps[0].x!=cx+cx/2||stamps[0].y!=cy)return -3;
        m.layout(1,h,100,200,-90);
        if(stamps.size()!=1||stamps[0].x!=cx-cx/2||stamps[0].y!=cy)return -4;
    }
    return 1;
}
