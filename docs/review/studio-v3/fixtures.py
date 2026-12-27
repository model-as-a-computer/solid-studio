#!/usr/bin/env python3
"""Generate anonymous, deterministic Studio QA inputs. Writes only to a new directory."""
from pathlib import Path
from collections import Counter
from math import cos, sin, pi, sqrt
from struct import pack
import sys


def sub(a, b):
    return tuple(x-y for x, y in zip(a, b))


def cross(a, b):
    x, y, z = a
    u, v, w = b
    return y*w-z*v, z*u-x*w, x*v-y*u


def unit(v):
    length = sqrt(sum(x*x for x in v))
    return tuple(x/length for x in v)


def quad(a, b, c, d):
    return [(a, b, c), (a, c, d)]


def box(x, y, z, w, h, d):
    a, b, c, e = (x,y,z), (x+w,y,z), (x+w,y+h,z), (x,y+h,z)
    A, B, C, E = [(i,j,k+d) for i,j,k in (a,b,c,e)]
    return (quad(e,c,b,a)+quad(A,B,C,E)+quad(a,b,B,A)+
            quad(b,c,C,B)+quad(c,e,E,C)+quad(e,a,A,E))


def bore(w=60, h=52, d=24, diameter=22):
    """A square-cornered block with a 64-segment concentric through-bore."""
    n = 64
    ends = []
    for i in range(n):
        x, y = cos(i*2*pi/n), sin(i*2*pi/n)
        outer = max(abs(x),abs(y))
        uv = (w/2*(1+x/outer), h/2*(1+y/outer))
        xy = (w/2+x*diameter/2, h/2+y*diameter/2)
        ends.append(((*uv,0), (*uv,d), (*xy,0), (*xy,d)))
    tris = []
    for i, (a,A,b,B) in enumerate(ends):
        c,C,e,E = ends[(i+1)%n]
        tris += quad(a,c,C,A)+quad(e,b,B,E)+quad(b,e,c,a)+quad(A,C,E,B)
    return tris


def write_mesh(path, *shells):
    tris = []
    for shell in shells:
        edges = Counter((a,b) for tri in shell for a,b in zip(tri,tri[1:]+tri[:1]))
        assert all(count==1 and edges[b,a]==1 for (a,b),count in edges.items())
        volume6 = sum(sum(x*y for x,y in zip(a,cross(b,c))) for a,b,c in shell)
        assert volume6 > 0
        tris.extend(shell)
    path.parent.mkdir(exist_ok=True,parents=True)
    with path.open('xb') as f:
        f.write(pack('<80sI',b'QA | millimetres | closed shells',len(tris)))
        for a,b,c in tris:
            normal = unit(cross(sub(b,a),sub(c,a)))
            f.write(pack('<12fH',*normal,*a,*b,*c,0))


def generate(root):
    root.mkdir(parents=True,exist_ok=False)
    # A mechanical assembly with 0.1 mm nominal gaps, no process names or metadata.
    write_mesh(root/'m03.stl',bore(),box(60.1,17,6,140,18,12),box(-1,-1,24.1,62,54,10))
    flat = box(0,0,0,58,32,12)
    write_mesh(root/'plain.stl',flat)
    write_mesh(root/'air.stl',flat,box(158,0,0,58,32,12))
    write_mesh(root/'overlap.stl',flat,box(48,0,0,58,32,12))
    write_mesh(root/'forty.stl',*(box(i%8*15,i//8*15,0,10,10,6) for i in range(40)))
    write_mesh(root/'small.stl',box(0,0,0,3,2,1))
    write_mesh(root/'long.stl',box(0,0,0,320,16,4))
    write_mesh(root/'rev1'/'part.stl',box(0,0,0,30,20,2))
    write_mesh(root/'rev2'/'part.stl',box(0,0,0,18,44,18))
    (root/'invalid.stl').write_bytes(b'Not an STL\n')
    (root/'partial.urdf').write_text("""<?xml version="1.0"?>
<robot name="partial">
  <link name="first">
    <visual><geometry><mesh filename="plain.stl" scale="0.001 0.001 0.001"/></geometry></visual>
  </link>
  <link name="second">
    <visual><geometry><mesh filename="nowhere.stl" scale="0.001 0.001 0.001"/></geometry></visual>
  </link>
  <joint name="fixed" type="fixed">
    <parent link="first"/><child link="second"/><origin xyz="0.06 0 0" rpy="0 0 0"/>
  </joint>
</robot>
""", encoding='utf-8')


if __name__ == '__main__':
    if len(sys.argv)!=2:
        raise SystemExit('Usage: python3 fixtures.py NEW_DIRECTORY')
    generate(Path(sys.argv[1]))

