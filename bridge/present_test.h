// Debug-only software D3D12 render and readback. No window or game required.
extern "C" int collectors_flicker_test(){
    OverlayState state;
    state.drawn.store(GetTickCount64());
    if(tabActive(state))return 12;
    state.tabDrawn.store(GetTickCount64());
    if(!tabActive(state))return 13;
    state.w=1920;state.h=1080;
    state.atlas=std::make_shared<AtlasData>();
    state.mask=std::make_shared<std::vector<unsigned char>>(1,1);
    HudSnapshot hud;
    // Cold start with a valid swap chain but no Windows client or HUD.
    OverlayState cold;
    cold.atlas=state.atlas;
    Tile tiles[13]{};
    tiles[0]={480,192,96,96};
    publishView(cold,tiles,13,0,true);
    if(!cold.published.load() || !hud.refresh(cold,1920,1080) || hud.mask)return 5;
    std::vector<Stamp> sidebar;
    hud.rows.append(sidebar,1080);
    if(sidebar.size()!=13 || sidebar[0].x!=132 || sidebar[0].y!=142 ||
       sidebar.back().y!=910 || sidebar[0].tile.x!=480)return 6;
    sidebar.clear();
    hud.rows.set(tiles,13,1u<<8);
    hud.rows.append(sidebar,1080);
    if(sidebar.size()!=14 || sidebar[0].status!=rightPrompt ||
       sidebar[0].x!=480 || sidebar[0].y!=142 || sidebar[1].x!=132)return 8;
    publishView(cold,tiles,UINT32_MAX,0,false,{672,192,96,96});
    if(!hud.refresh(cold,1920,1080))return 9;
    sidebar.clear();
    hud.rows.append(sidebar,1080);
    if(sidebar.size()!=1||sidebar[0].x!=56||sidebar[0].y!=422||sidebar[0].tile.x!=672)return 10;
    publishView(cold,tiles,UINT32_MAX,0,false);
    if(!hud.refresh(cold,1920,1080)||hud.rows.tab.w)return 11;
    if(!hud.refresh(cold,1920,1080) || hud.rows.count || hud.sidebar)return 7;
    if(!hud.refresh(state,1920,1080))return 1;
    bool stable=false;
    {
        std::lock_guard worker(state.guard);
        state.mask.reset();
        std::thread present([&]{
            stable=hud.refresh(state,1920,1080) && hud.mask &&
                !hud.refresh(state,1280,720);
        });
        present.join();
    }
    if(!stable || !hud.refresh(state,1920,1080) || hud.mask)return 2;
    Canvas map;
    MapPin p[2]{};
    p[1].id=1;
    for(int i=0;i<100;++i){
        float x=600.f+i*0.13f;
        p[0].y=p[1].y=0.5f;
        p[0].x=x/1920;
        p[1].x=(x+23.6f)/1920;
        p[1].selected=i%2;
        map.layout(p,2,1920,1080,false);
        if(map.now.size()!=1 || map.now.front().id!=p[1].selected)return 3;
        p[1].x=(x+24.2f)/1920;
        map.layout(p,2,1920,1080,false);
        if(map.now.size()!=2)return 4;
    }
    return 0;
}
extern "C" int collectors_warp_test(){
#define OK_DX(expr) if(FAILED(expr))return __LINE__
    ComPtr<IDXGIFactory4> factory;
    ComPtr<IDXGIAdapter> adapter;
    ComPtr<ID3D12Device> device;
    OK_DX(CreateDXGIFactory1(IID_PPV_ARGS(&factory)));
    OK_DX(factory->EnumWarpAdapter(IID_PPV_ARGS(&adapter)));
    OK_DX(D3D12CreateDevice(adapter.Get(),D3D_FEATURE_LEVEL_11_0,IID_PPV_ARGS(&device)));
    ComPtr<ID3D12CommandQueue> queue;
    D3D12_COMMAND_QUEUE_DESC q{};
    OK_DX(device->CreateCommandQueue(&q,IID_PPV_ARGS(&queue)));
    ComPtr<ID3D12CommandAllocator> alloc;
    OK_DX(device->CreateCommandAllocator(q.Type,IID_PPV_ARGS(&alloc)));
    ComPtr<ID3D12GraphicsCommandList> list;
    OK_DX(device->CreateCommandList(0,q.Type,alloc.Get(),nullptr,IID_PPV_ARGS(&list)));
    PresentFrame frame{56,256,128,28,nullptr,device.Get(),queue.Get(),list.Get()};
    DirectPins renderer;
    AtlasData tex{2,2,std::vector<uint32_t>(4,0xffffcc00)};
    if(!renderer.init(frame,tex))return __LINE__;
    D3D12_HEAP_PROPERTIES heap{};heap.Type=D3D12_HEAP_TYPE_DEFAULT;
    D3D12_RESOURCE_DESC target{};
    target.Dimension=D3D12_RESOURCE_DIMENSION_TEXTURE2D;target.Width=256;target.Height=128;
    target.DepthOrArraySize=target.MipLevels=target.SampleDesc.Count=1;
    target.Format=DXGI_FORMAT_R8G8B8A8_UNORM;target.Flags=D3D12_RESOURCE_FLAG_ALLOW_RENDER_TARGET;
    ComPtr<ID3D12Resource> rt,read;
    OK_DX(device->CreateCommittedResource(&heap,D3D12_HEAP_FLAG_NONE,&target,D3D12_RESOURCE_STATE_RENDER_TARGET,nullptr,IID_PPV_ARGS(&rt)));
    heap.Type=D3D12_HEAP_TYPE_READBACK;
    target.Dimension=D3D12_RESOURCE_DIMENSION_BUFFER;target.Width=256*128*4;target.Height=1;
    target.Layout=D3D12_TEXTURE_LAYOUT_ROW_MAJOR;target.Format=DXGI_FORMAT_UNKNOWN;target.Flags=D3D12_RESOURCE_FLAG_NONE;
    OK_DX(device->CreateCommittedResource(&heap,D3D12_HEAP_FLAG_NONE,&target,D3D12_RESOURCE_STATE_COPY_DEST,nullptr,IID_PPV_ARGS(&read)));
    ComPtr<ID3D12DescriptorHeap> descriptors;
    D3D12_DESCRIPTOR_HEAP_DESC hd{D3D12_DESCRIPTOR_HEAP_TYPE_RTV,1};
    OK_DX(device->CreateDescriptorHeap(&hd,IID_PPV_ARGS(&descriptors)));
    auto handle=descriptors->GetCPUDescriptorHandleForHeapStart();
    device->CreateRenderTargetView(rt.Get(),nullptr,handle);
    D3D12_VIEWPORT vp{0,0,256,128,0,1};D3D12_RECT rect{0,0,256,128};
    list->RSSetViewports(1,&vp);list->RSSetScissorRects(1,&rect);
    list->OMSetRenderTargets(1,&handle,FALSE,nullptr);
    float empty[4]{};
    list->ClearRenderTargetView(handle,empty,0,nullptr);
    renderer.layout.now={{32,64,32,{0,0,2,2},1,0},{96,64,32,{32768,0,2,2},2,0},
        {160,64,32,{0,0,2,2},3,1},{232,64,32,{0,0,2,2},4,0}};
    std::vector<unsigned char> mask(256*128);mask[64*256+232]=1;
    renderer.hud.hint={36,52,54,76};
    renderer.draw(frame,tex,&mask);
    D3D12_RESOURCE_BARRIER barrier{};
    barrier.Transition={rt.Get(),0,D3D12_RESOURCE_STATE_RENDER_TARGET,D3D12_RESOURCE_STATE_COPY_SOURCE};
    list->ResourceBarrier(1,&barrier);
    D3D12_TEXTURE_COPY_LOCATION src{},dst{};
    src.pResource=rt.Get();src.Type=D3D12_TEXTURE_COPY_TYPE_SUBRESOURCE_INDEX;
    dst.pResource=read.Get();dst.Type=D3D12_TEXTURE_COPY_TYPE_PLACED_FOOTPRINT;
    dst.PlacedFootprint.Footprint={DXGI_FORMAT_R8G8B8A8_UNORM,256,128,1,1024};
    list->CopyTextureRegion(&dst,0,0,0,&src,nullptr);
    OK_DX(list->Close());
    ComPtr<ID3D12Fence> fence;
    OK_DX(device->CreateFence(0,D3D12_FENCE_FLAG_NONE,IID_PPV_ARGS(&fence)));
    ID3D12CommandList* cmd=list.Get();
    queue->ExecuteCommandLists(1,&cmd);
    OK_DX(queue->Signal(fence.Get(),1));
    OK_DX(fence->SetEventOnCompletion(1,nullptr));
    void* bits=nullptr;
    OK_DX(read->Map(0,nullptr,&bits));
    auto row=static_cast<uint32_t*>(bits)+64*256;
    bool correct=row[0]==0&&row[32]==0xff00ccff&&row[35]==0xff00ccff&&row[36]==0&&row[96]==0xffffffff&&
        row[160]==0x87147087&&row[232]==0&&row[233]==0xff00ccff;
    read->Unmap(0,nullptr);
    return correct?0:__LINE__;
#undef OK_DX
}
