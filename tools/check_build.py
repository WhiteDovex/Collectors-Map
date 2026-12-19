"""Offline test of the actual release DLL and the title mapping ABI.

Only selected signature bytes and relocated pointer slots are copied into
an isolated data buffer in this test process. No game code is executed.
"""
from pathlib import Path
import ctypes as c
import os
import struct
import sys
import subprocess
import shutil
import tempfile
import pefile
root=Path(__file__).resolve().parents[1]
games=root.parents[2]
title=Path(os.environ.get("COLLECTORS_TEST_IMAGE",games/'GTA6.Xbox.v1.0.2.1-CYBERLEEK/game_scarlett_master.exe'))
dll=root/'target/release/collectors_map.dll'
if len(sys.argv)==1:
    pe=pefile.PE(str(dll))
    imports={i.dll.lower() for i in pe.DIRECTORY_ENTRY_IMPORT}
    assert not any(i.startswith((b'vcruntime', b'msvcp',b'scripthook',b'larp',b'vise',b'cnf')) for i in imports),imports
    with tempfile.TemporaryDirectory() as tmp:
        relocated=Path(tmp)/'Map extension.dll'
        shutil.copyfile(dll,relocated)
        for mode in ('sixm','sixm-host','bad-flag','mismatch','selector-mismatch','normal','portable'):
            subprocess.run([sys.executable,str(Path(__file__).resolve()),mode,str(relocated)],cwd=tmp,check=True,
                           env=dict(os.environ,COLLECTORS_TEST_IMAGE=str(title.resolve())))
    raise SystemExit
mode=sys.argv[1]
if mode=='portable':
    dll=Path(sys.argv[2])
os.environ.pop('CNF_SIXM',None)
os.environ.pop('LARP_LOAD_DLLS',None)
if mode in ('normal','sixm','bad-flag'):
    os.environ['CNF_SIXM']={'normal':'0','sixm':'1','bad-flag':'unknown'}[mode]
if mode=='sixm-host':
    os.environ['LARP_LOAD_DLLS']=str(dll)+';C:/fork/mods/SixM_Host.dll'
game=pefile.PE(str(title),fast_load=True)
base0=game.OPTIONAL_HEADER.ImageBase
# Verify the controller path independently from the DLL's own guards.
# The return addresses are from the saved map focus transition stack.
def check_call(site, target):
    op, rel=struct.unpack('<Bi',game.get_data(site,5))
    assert op==0xe8 and site+5+rel==target,hex(site)
# Camera owner, world -> view -> projection -> viewport, pan and terrain.
check_call(0x2322ec3,0x2324020)
check_call(0x2a7eb31,0x2a7d600)
check_call(0x2a7d63b,0x2a7d5d0)
check_call(0x2a7d5ec,0x20b5230)
check_call(0x20b524a,0x4f1d350)
check_call(0x22daaf2,0x22c8290)
check_call(0x22dab06,0x22c7640)
assert game.get_data(0x22daac0,12)==bytes.fromhex("564883ec60c57829442450c5")
assert game.get_data(0x2324020,12)==bytes.fromhex("56574883ec28e8459cfe0248")
check_call(0x583fcb3,0x22beda0)
check_call(0x23304f3,0x230b6e0)
check_call(0x230b742,0x230b790)
check_call(0x230b7d1,0x230b020)
check_call(0x232ff80,0x57ceda0)
check_call(0x57cee42,0x232e4f0)
check_call(0x232949d,0x22f8fb0)
assert game.get_qword_at_rva(0x631af80)==base0+0x2a2d040
assert game.get_data(0x2a3765d,6)==bytes.fromhex('03 86 e8 01 00 00')
k=c.WinDLL('kernel32',use_last_error=True)
k.VirtualAlloc.restype=c.c_void_p
b=k.VirtualAlloc(None,game.OPTIONAL_HEADER.SizeOfImage,0x3000,4)
assert b
mod=c.CDLL(str(dll))
mod.collectors_map_title_image_base.restype=c.c_size_t
sites=[0x100c5e9,0x5a54e5d,0x22e4380,0x583fcb3,0x23304f3,0x232e52e,0x232949d]
detours=[0x375d280,0x233a700,0x22f8eb0,0x1b96760,0x100ae30,0x22e4180,0x2329450]
pointers=[0x631af80,0x631b3b8,0x6318d70,0x6864bd0,0x61ab1b0,0x631b330,0x631b368,0x61bae88,0x62f6db0]
extra=[0x232e535,0x232e544,0x57cee42,0x230b6e0,
       0x100c800,0x1998390,0x100c610,0x5a55040,0x22e43e0,0x233a7bc,
       0xc884b0,0x14e7310,0x1b18240,0x1b18260,0x3877d0,0x787a70,0x8e8520,0x22beda0,0x5a550e0]
for pos in sites+detours+extra:
    c.memmove(b+pos,game.get_data(pos,32),32)
for pos in pointers:
    p=game.get_qword_at_rva(pos)
    c.c_uint64.from_address(b+pos).value=b+p-base0
if mode=='mismatch':
    c.c_uint8.from_address(b+sites[0]).value=0
if mode=='selector-mismatch':
    c.c_uint8.from_address(b+0x232e52e).value=0
before={pos:c.string_at(b+pos,8) for pos in sites+detours+pointers+extra}
info=struct.pack('<IIQQQ',32,1,b,game.OPTIONAL_HEADER.SizeOfImage,0)
assert mod.victory_on_title_mapped(info)==0
if mode not in ('normal','portable'):
    assert mod.collectors_map_title_image_base()==0
    assert all(c.string_at(b+pos,8)==v for pos,v in before.items())
    print(mode, 'stock bytes unchanged')
else:
    assert mod.collectors_map_title_image_base()==b,'the production installer declined this build'
    for pos in sites+detours:
        opcode,offset=struct.unpack('<Bi',c.string_at(b+pos,5))
        assert opcode==(0xe8 if pos in sites else 0xe9),hex(pos)
        destination=b+pos+5+offset
        assert c.string_at(destination,6)==bytes.fromhex('ff 25 00 00 00 00')
        assert c.c_size_t.from_address(destination+6).value>=mod._handle
    assert all(c.string_at(b+pos,8)!=before[pos] for pos in pointers[-3:])
    assert all(c.string_at(b+pos,8)==before[pos] for pos in pointers[:-3]+extra)
    assert c.string_at(b+0x232e533,2)==b'\x90\x90'
    print(mode,len(sites),'calls,',len(detours),'detours and three UI slots verified on the test image')
