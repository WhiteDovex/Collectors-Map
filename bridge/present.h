// SHVI v1.12 supplies a borrowed open graphics list with the backbuffer
// already bound. Leave submission, transitions and fences to the host.
using Microsoft::WRL::ComPtr;
struct PresentFrame {
    UINT size,width,height,format;
    void* swap;
    ID3D12Device* device;
    ID3D12CommandQueue* queue;
    ID3D12GraphicsCommandList* list;
    UINT index,reserved;
};
static_assert(sizeof(PresentFrame)==56 && offsetof(PresentFrame,list)==40);
extern "C" unsigned collectors_present_icons(MapPin*,unsigned);
extern "C" void collectors_render_status(int);
struct AtlasData { UINT w{},h{}; std::vector<uint32_t> bgra; };
struct RowIcons {
    Tile tab{};
    Tile tiles[visible]{};
    unsigned count{},phase{};
    void set(const Tile* rows,unsigned n,unsigned offset){
        count=n<=visible && (offset&255)<128 && (offset>>8)<=n ? n:0;
        phase=offset;
        if(count)std::memcpy(tiles,rows,count*sizeof(Tile));
    }
    void append(std::vector<Stamp>& stamps,int h) const {
        int d=Strip::scale(32,h);
        if(tab.w)stamps.push_back({Strip::scale(tabX,h),Strip::scale(tabY,h),d,tab,0,0});
        for(unsigned i=0;i<count;++i){
            int y=Strip::scale(110,h)+MulDiv(32+128*int(i)-int(phase&255),h,2160);
            if((phase>>8)==i+1 && y>=0 && y+d<=h)
                stamps.push_back({Strip::scale(480,h),y+d/2,d,tiles[i],0,rightPrompt});
            if(y>=0 && y+d<=h)
                stamps.push_back({Strip::scale(116,h)+d/2,y+d/2,d,tiles[i],0,0});
        }
    }
};
struct OverlayState {
    RECT hint{};
    std::mutex guard;
    std::shared_ptr<const AtlasData> atlas;
    std::shared_ptr<const std::vector<unsigned char>> mask;
    int w{},h{};
    bool sidebar{};
    RowIcons rows;
    std::atomic<ULONGLONG> drawn{0},published{0};
    std::atomic<ULONGLONG> tabDrawn{0};
};
bool tabActive(const OverlayState& state){
    auto drawn=state.tabDrawn.load(),now=GetTickCount64();
    return drawn&&(drawn>=now||now-drawn<100);
}
OverlayState& overlayState(){static auto* state=new OverlayState;return *state;}
bool directActive(const OverlayState& state, ULONGLONG grace=180){
    auto drawn=state.drawn.load(),now=GetTickCount64();
    return drawn&&(drawn>=now||now-drawn<grace);
}
// Publish even if Windows can't supply a foreground client or a layered
// window. Present owns its dimensions and needs neither to draw the atlas.
void publishView(OverlayState& state,const Tile* rows,unsigned n,unsigned phase,bool sidebar,Tile tab={}){
    std::lock_guard lock(state.guard);
    state.rows.set(rows,n,phase);
    state.rows.tab=tab;
    state.sidebar=sidebar;
    state.published.store(GetTickCount64());
}
void prepareAtlas(Strip& strip){
    auto& state=overlayState();
    {std::lock_guard lock(state.guard);if(state.atlas)return;}
    auto data=std::make_shared<AtlasData>();
    data->w=strip.image->GetWidth();data->h=strip.image->GetHeight();
    Gdiplus::Rect bounds(0,0,data->w,data->h);
    Gdiplus::BitmapData bits{};
    data->bgra.resize(size_t(data->w)*data->h);
    if(strip.image->LockBits(&bounds,Gdiplus::ImageLockModeRead,PixelFormat32bppPARGB,&bits)!=Gdiplus::Ok)return;
    for(UINT y=0;y<data->h;++y)std::memcpy(data->bgra.data()+y*data->w,
        static_cast<const BYTE*>(bits.Scan0)+ptrdiff_t(y)*bits.Stride,data->w*4);
    strip.image->UnlockBits(&bits);
    std::lock_guard lock(state.guard);state.atlas=data;
}
bool publishHud(int w,int h,bool sidebar,const HudMask& hud,bool changed){
    auto& state=overlayState();
    std::unique_lock lock(state.guard);
    if(state.w!=w||state.h!=h||changed||state.sidebar!=sidebar){
        lock.unlock();
        std::shared_ptr<std::vector<unsigned char>> mask;
        if(!hud.holes.empty()){
            mask=std::make_shared<std::vector<unsigned char>>(size_t(w)*h);
            for(int p:hud.holes)if(unsigned(p)<mask->size())(*mask)[p]=1;
        }
        lock.lock();
        state.w=w;state.h=h;state.mask=mask;
    }
    state.sidebar=sidebar;
    state.hint=hud.hint;
    return directActive(state);
}
constexpr char pinShader[]=R"(
cbuffer Pin:register(b0) {
 float4 rect;
 uint4 tile;
 uint4 blocked[8];
 float4 hint;
};
ByteAddressBuffer atlas:register(t0);
struct Vertex {float4 pos:SV_POSITION;float2 uv:TEXCOORD;};
Vertex vs(uint id:SV_VertexID){
 Vertex o;
 o.uv=float2(id&1,id>>1);
 o.pos=float4(rect.xy+rect.zw*o.uv,0,1);
 return o;
}
float4 pixel(int2 ij){
 uint2 p=(uint2)clamp(ij,0,int2(tile.zz)-1);
 uint c=atlas.Load((tile.x+p.y*tile.y+p.x)*4);
 return float4((c>>16)&255,(c>>8)&255,c&255,c>>24)/255.0;
}
float4 ps(Vertex i):SV_TARGET{
 if(all(i.pos.xy>=hint.xy) && all(i.pos.xy<hint.zw))discard;
 if(tile.w&16){
  float2 q=i.uv*32-16;
  float a=saturate(0.5+min(min(4.5-abs(q.y),13.5-q.x),q.x-1.0-abs(q.y)));
  return float4(a,a,a,a);
 }
 if(tile.w&4){
  uint2 b=min(uint2(i.uv*32),31u);
  if(blocked[b.y/4][b.y%4]&(1u<<b.x))discard;
 }
 float2 f=i.uv*tile.z-0.5;
 int2 p=(int2)floor(f);
 f=frac(f);
 float4 c=lerp(lerp(pixel(p),pixel(p+int2(1,0)),f.x),
               lerp(pixel(p+int2(0,1)),pixel(p+1),f.x),f.y);
 if(tile.w&1)c.rgb=c.rrr;
 if(tile.w&8){
   c=c*.45+c.rrrr*.08;
 }
 else if(tile.w&2){
   float l=dot(c.rgb,float3(.299,.587,.114));
   c.rgb=lerp(c.rgb,l.xxx,.2);
   c*=l<.188?.68:.52;
 }
 return c;
}
)";
// Reuse only immutable HUD data during a worker publication. The camera
// and pin list must still advance on this Present, even during a mask swap.
struct HudSnapshot {
    RECT hint{};
    RowIcons rows;
    std::shared_ptr<const AtlasData> atlas;
    std::shared_ptr<const std::vector<unsigned char>> mask;
    int w{},h{};
    bool sidebar{};
    bool refresh(OverlayState& state,int width,int height){
        std::unique_lock lock(state.guard,std::try_to_lock);
        if(lock){
            atlas=state.atlas;
            // The desktop sample is in client pixels. Present can be at
            // a different resolution even for the same map frame.
            hint={};
            if(state.hint.right && state.w>0 && state.h>0){
                auto x=[&](int px){return width/2+MulDiv(px-state.w/2,height,state.h);};
                hint={x(state.hint.left),MulDiv(state.hint.top,height,state.h),
                      x(state.hint.right),MulDiv(state.hint.bottom,height,state.h)};
            }
            mask=state.w==width && state.h==height ? state.mask : nullptr;
            w=width;h=height;sidebar=state.sidebar;
            rows=state.rows;
        }
        return atlas && w==width && h==height && height>=360 && height<=8640 &&
               width>=height && int64_t(width)*height<=34000000;
    }
};
struct DirectPins {
    HudSnapshot hud;
    std::vector<unsigned char> guardMask;
    int guardWidth{},guardHeight{};
    const std::vector<unsigned char>* activeMask(){
        if(hud.mask)return hud.mask.get();
        if(guardWidth!=hud.w || guardHeight!=hud.h){
            HudMask fallback;
            fallback.protect(hud.w,hud.h,hud.sidebar,0);
            guardMask.assign(size_t(hud.w)*hud.h,0);
            for(int p:fallback.holes)if(unsigned(p)<guardMask.size())guardMask[p]=1;
            guardWidth=hud.w;guardHeight=hud.h;
        }
        return &guardMask;
    }
    std::unordered_map<uint64_t,bool> goldTiles;
    ComPtr<ID3D12RootSignature> root;
    ComPtr<ID3D12PipelineState> pipeline;
    ComPtr<ID3D12Resource> atlas;
    ID3D12Device* device{};
    UINT format{};
    Canvas layout;
    std::vector<MapPin> pins;
    bool init(const PresentFrame& f,const AtlasData& data){
        device=f.device;format=f.format;
        D3D12_ROOT_PARAMETER params[2]{};
        params[0].ParameterType=D3D12_ROOT_PARAMETER_TYPE_32BIT_CONSTANTS;
        params[0].Constants.Num32BitValues=44;
        params[1].ParameterType=D3D12_ROOT_PARAMETER_TYPE_SRV;
        params[1].ShaderVisibility=D3D12_SHADER_VISIBILITY_PIXEL;
        D3D12_ROOT_SIGNATURE_DESC desc{2,params,0,nullptr,D3D12_ROOT_SIGNATURE_FLAG_NONE};
        ComPtr<ID3DBlob> sig,vs,ps;
        if(FAILED(D3D12SerializeRootSignature(&desc,D3D_ROOT_SIGNATURE_VERSION_1,&sig,nullptr))||
           FAILED(device->CreateRootSignature(0,sig->GetBufferPointer(),sig->GetBufferSize(),IID_PPV_ARGS(&root))))return false;
        auto compile=[](const char* entry,const char* profile,ID3DBlob** code){
            return D3DCompile(pinShader,sizeof(pinShader)-1,nullptr,nullptr,nullptr,entry,profile,0,0,code,nullptr);
        };
        if(FAILED(compile("vs","vs_5_0",&vs))||FAILED(compile("ps","ps_5_0",&ps)))return false;
        D3D12_GRAPHICS_PIPELINE_STATE_DESC p{};
        p.pRootSignature=root.Get();
        p.VS={vs->GetBufferPointer(),vs->GetBufferSize()};
        p.PS={ps->GetBufferPointer(),ps->GetBufferSize()};
        p.SampleMask=UINT_MAX;p.SampleDesc.Count=1;
        p.PrimitiveTopologyType=D3D12_PRIMITIVE_TOPOLOGY_TYPE_TRIANGLE;
        p.RasterizerState.FillMode=D3D12_FILL_MODE_SOLID;
        p.RasterizerState.CullMode=D3D12_CULL_MODE_NONE;
        p.RasterizerState.DepthClipEnable=TRUE;
        p.NumRenderTargets=1;p.RTVFormats[0]=DXGI_FORMAT(format);
        p.BlendState.RenderTarget[0]={TRUE,FALSE,D3D12_BLEND_ONE,D3D12_BLEND_INV_SRC_ALPHA,D3D12_BLEND_OP_ADD,
            D3D12_BLEND_ONE,D3D12_BLEND_INV_SRC_ALPHA,D3D12_BLEND_OP_ADD,D3D12_LOGIC_OP_NOOP,D3D12_COLOR_WRITE_ENABLE_ALL};
        if(FAILED(device->CreateGraphicsPipelineState(&p,IID_PPV_ARGS(&pipeline))))return false;
        D3D12_HEAP_PROPERTIES heap{};heap.Type=D3D12_HEAP_TYPE_UPLOAD;
        D3D12_RESOURCE_DESC buffer{};
        buffer.Dimension=D3D12_RESOURCE_DIMENSION_BUFFER;buffer.Width=data.bgra.size()*4;
        buffer.Height=buffer.DepthOrArraySize=buffer.MipLevels=buffer.SampleDesc.Count=1;
        buffer.Layout=D3D12_TEXTURE_LAYOUT_ROW_MAJOR;
        if(FAILED(device->CreateCommittedResource(&heap,D3D12_HEAP_FLAG_NONE,&buffer,
            D3D12_RESOURCE_STATE_GENERIC_READ,nullptr,IID_PPV_ARGS(&atlas))))return false;
        void* dst=nullptr;D3D12_RANGE empty{};
        if(FAILED(atlas->Map(0,&empty,&dst)))return false;
        std::memcpy(dst,data.bgra.data(),buffer.Width);atlas->Unmap(0,nullptr);
        pins.resize(16384);
        return true;
    }
    void draw(const PresentFrame& f,const AtlasData& tex,const std::vector<unsigned char>* mask){
        auto list=f.list;
        list->SetPipelineState(pipeline.Get());
        list->SetGraphicsRootSignature(root.Get());
        list->SetGraphicsRootShaderResourceView(1,atlas->GetGPUVirtualAddress());
        list->IASetPrimitiveTopology(D3D_PRIMITIVE_TOPOLOGY_TRIANGLESTRIP);
        const int w=f.width,h=f.height;
        for(auto it=layout.now.rbegin();it!=layout.now.rend();++it){
            auto& a=*it;
            auto t=a.tile;
            unsigned u=t.x&0x7fff;
            if(!t.w||t.w!=t.h||u+t.w>tex.w||t.y+t.h>tex.h)continue;
            UINT style=a.status==rightPrompt?16u:t.x>>15;
            if(a.status==1){
                bool gold=false;
                if(!style){
                    const auto key=(uint64_t(t.w)<<32)|(uint64_t(t.y)<<16)|u;
                    auto [entry,added]=goldTiles.try_emplace(key,false);
                    if(added)entry->second=goldGlyph(tex.bgra.data()+t.y*tex.w+u,tex.w,t.w,t.h);
                    gold=entry->second;
                }
                style|=gold?8u:2u;
            }
            int x=a.x-a.d/2,y=a.y-a.d/2;
            struct Constants{float rect[4];UINT tile[4];UINT rows[32];float hint[4];};
            Constants k{{2.f*x/w-1,1-2.f*y/h,2.f*a.d/w,-2.f*a.d/h},
                {t.y*tex.w+u,tex.w,t.w,style},{},
                {float(hud.hint.left),float(hud.hint.top),float(hud.hint.right),float(hud.hint.bottom)}};
            if(mask&&x+a.d>=w-Strip::scale(300,h)){
                for(int j=0;j<a.d;++j)for(int i=0;i<a.d;++i)
                    if((*mask)[(y+j)*w+x+i]){
                        k.rows[(j*32+16)/a.d]|=1u<<((i*32+16)/a.d);
                        k.tile[3]|=4;
                    }
            }
            list->SetGraphicsRoot32BitConstants(0,44,&k,0);
            list->DrawInstanced(4,1,0,0);
        }
    }
};
extern "C" void collectors_present(const void* context,void*){
    const auto* f=static_cast<const PresentFrame*>(context);
    if(!f||f->size!=sizeof(PresentFrame)||!f->device||!f->list||
       (f->format!=DXGI_FORMAT_R8G8B8A8_UNORM&&f->format!=DXGI_FORMAT_B8G8R8A8_UNORM))return;
    auto& state=overlayState();
    const auto published=state.published.load();
    const auto tick=GetTickCount64();
    if(!published || (tick>published && tick-published>250))return;
    // Immutable GPU allocations stay alive through the final submitted frame.
    static auto* renderer=new DirectPins;
    static std::mutex serial;
    std::unique_lock exclusive(serial,std::try_to_lock);
    if(!exclusive)return;
    auto& hud=renderer->hud;
    if(!hud.refresh(state,int(f->width),int(f->height)))return;
    static bool ready=false;
    if(!renderer->device)ready=renderer->init(*f,*hud.atlas);
    if(!ready||renderer->device!=f->device||renderer->format!=f->format)return;
    auto& pins=renderer->pins;
    auto n=collectors_present_icons(pins.data(),unsigned(pins.size()));
    if(n>pins.size()){
        if(!hud.rows.tab.w)return;
        renderer->layout.now.clear();
        RowIcons onlyTab;
        onlyTab.tab=hud.rows.tab;
        onlyTab.append(renderer->layout.now,f->height);
        renderer->draw(*f,*hud.atlas,renderer->activeMask());
        state.tabDrawn.store(GetTickCount64());
        state.drawn.store(GetTickCount64());
        return;
    }
    // A view with no visible markers still has a functioning presenter.
    // Keep ownership across empty stretches to avoid a desktop double draw.
    renderer->layout.layout(pins.data(),n,f->width,f->height,hud.sidebar);
    hud.rows.append(renderer->layout.now,f->height);
    if(!renderer->layout.now.empty())renderer->draw(*f,*hud.atlas,renderer->activeMask());
    if(hud.rows.tab.w)state.tabDrawn.store(GetTickCount64());
    state.drawn.store(GetTickCount64());
}
