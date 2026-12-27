#!/usr/bin/env python3
"""Write a neutral, four-solid electronics enclosure STEP. No external CAD API needed."""
from pathlib import Path
from collections import Counter
from itertools import product
import sys


def orthogonal_solid(positive, negative):
    """Boundary of an exact orthogonal CSG solid as a manifold of planar quads."""
    all_boxes = positive + negative
    axes = [sorted({b[i] for b in all_boxes for i in (k,k+3)}) for k in range(3)]
    def contains(boxes, p):
        return any(all(b[i] < p[i] < b[i+3] for i in range(3)) for b in boxes)
    faces = {}
    volume = 0
    for i,j,k in product(*(range(len(a)-1) for a in axes)):
        x,y,z = axes[0][i],axes[1][j],axes[2][k]
        X,Y,Z = axes[0][i+1],axes[1][j+1],axes[2][k+1]
        p = ((X+x)/2,(Y+y)/2,(Z+z)/2)
        if not contains(positive,p) or contains(negative,p):
            continue
        volume += (X-x)*(Y-y)*(Z-z)
        a,b,c,d = (x,y,z),(X,y,z),(X,Y,z),(x,Y,z)
        A,B,C,D = (x,y,Z),(X,y,Z),(X,Y,Z),(x,Y,Z)
        for face in ((a,d,c,b),(A,B,C,D),(a,b,B,A),(b,c,C,B),(c,d,D,C),(d,a,A,D)):
            key = tuple(sorted(face))
            if key in faces:
                del faces[key]
            else:
                faces[key] = face
    edge = Counter((a,b) for f in faces.values() for a,b in zip(f,f[1:]+f[:1]))
    assert all(n==1 and edge[b,a]==1 for (a,b),n in edge.items())
    return list(faces.values()),volume


def enclosure():
    # 90 x 60 x 20 tray with 2 mm walls and base, four PCB standoffs, snap windows and port.
    posts,holes = [],[]
    for x,y in product((11,79),(11,49)):
        posts.append((x-3.5,y-3.5,2,x+3.5,y+3.5,8))
        holes.append((x-1.6,y-1.6,2,x+1.6,y+1.6,12))
    tray = [(0,0,0,90,60,2),(0,0,2,2,60,20),(88,0,2,90,60,20),
            (2,0,2,88,2,20),(2,58,2,88,60,20)]
    windows = [(0,24,10,2,36,14),(88,24,10,90,36,14),(38,0,8,52,2,15)]
    # 0.2 mm free gap under cover. Two hooked tongues enter the tray windows.
    cover = [(0,0,20.2,90,60,22.2),
             (2.3,25,11,4,35,20.2),(1.1,25,11,2.3,35,13),
             (86,25,11,87.7,35,20.2),(87.7,25,11,88.9,35,13)]
    vents = [(x,17,20.2,x+3,43,22.2) for x in (26,33,40,47,54,61)]
    return [orthogonal_solid(tray+posts,windows+holes),orthogonal_solid(cover,vents),
            orthogonal_solid([(6,6,8.1,84,54,9.7)],holes),
            orthogonal_solid([(30,19,9.8,60,41,15.8)],[])]


def write_step(path, solids):
    """Analytic planes, shared straight edges and closed shells in one AP214 shape."""
    rows = []
    def add(s):
        rows.append(s)
        return '#'+str(len(rows))
    def nums(v):
        return '('+','.join(f'{x:.6f}' for x in v)+')'
    def links(names):
        return '('+','.join(names)+')'
    context = add("APPLICATION_CONTEXT('automotive design')")
    add(f"APPLICATION_PROTOCOL_DEFINITION('international standard','automotive_design',2000,{context})")
    product_context = add(f"PRODUCT_CONTEXT('',{context},'mechanical')")
    pd_context = add(f"PRODUCT_DEFINITION_CONTEXT('part definition',{context},'design')")
    product = add(f"PRODUCT('E04','E04','',({product_context}))")
    formation = add(f"PRODUCT_DEFINITION_FORMATION_WITH_SPECIFIED_SOURCE('','',{product},.NOT_KNOWN.)")
    pd = add(f"PRODUCT_DEFINITION('design','',{formation},{pd_context})")
    pds = add(f"PRODUCT_DEFINITION_SHAPE('','',{pd})")
    mm = add("(LENGTH_UNIT() NAMED_UNIT(*) SI_UNIT(.MILLI.,.METRE.))")
    rad = add("(NAMED_UNIT(*) PLANE_ANGLE_UNIT() SI_UNIT($,.RADIAN.))")
    sr = add("(NAMED_UNIT(*) SI_UNIT($,.STERADIAN.) SOLID_ANGLE_UNIT())")
    eps = add(f"UNCERTAINTY_MEASURE_WITH_UNIT(LENGTH_MEASURE(1.E-6),{mm},'distance_accuracy_value','')")
    rc = add(f"(GEOMETRIC_REPRESENTATION_CONTEXT(3) GLOBAL_UNCERTAINTY_ASSIGNED_CONTEXT(({eps})) "
             f"GLOBAL_UNIT_ASSIGNED_CONTEXT(({mm},{rad},{sr})) REPRESENTATION_CONTEXT('','3D'))")
    origin = add("CARTESIAN_POINT('',(0.,0.,0.))")
    directions = {}
    def vec(d):
        if d not in directions:
            directions[d] = add("DIRECTION('',"+nums(d)+")")
        return directions[d]
    def direction(a,b):
        return tuple((y>x)-(y<x) for x,y in zip(a,b))
    def normal(a,b):
        return tuple(a[i-2]*b[i-1]-a[i-1]*b[i-2] for i in range(3))
    axes = add(f"AXIS2_PLACEMENT_3D('',{origin},{vec((0,0,1))},{vec((1,0,0))})")
    shape = [axes]
    for n,(faces,volume) in enumerate(solids,1):
        points,vertices,edges = {},{},{}
        surfaces = []
        for f in faces:
            oe = []
            for a in f:
                if a not in points:
                    points[a] = add("CARTESIAN_POINT('',"+nums(a)+")")
                    vertices[a] = add(f"VERTEX_POINT('',{points[a]})")
            for a,b in zip(f,f[1:]+f[:1]):
                key = tuple(sorted((a,b)))
                if key not in edges:
                    v = add(f"VECTOR('',{vec(direction(a,b))},1.)")
                    line = add(f"LINE('',{points[a]},{v})")
                    edges[key] = (add(f"EDGE_CURVE('',{vertices[a]},{vertices[b]},{line},.T.)"),a)
                edge,first = edges[key]
                same = '.T.' if first==a else '.F.'
                oe.append(add(f"ORIENTED_EDGE('',*,*,{edge},{same})"))
            loop = add(f"EDGE_LOOP('',{links(oe)})")
            bound = add(f"FACE_OUTER_BOUND('',{loop},.T.)")
            u,v = direction(f[0],f[1]),direction(f[0],f[3])
            loc = add(f"AXIS2_PLACEMENT_3D('',{points[f[0]]},{vec(normal(u,v))},{vec(u)})")
            plane = add(f"PLANE('',{loc})")
            surfaces.append(add(f"ADVANCED_FACE('',({bound}),{plane},.T.)"))
        shell = add(f"CLOSED_SHELL('',{links(surfaces)})")
        shape.append(add(f"MANIFOLD_SOLID_BREP('P{n}',{shell})"))
        print('P%d  %d faces  %.4f mm3' % (n,len(faces),volume))
    rep = add(f"ADVANCED_BREP_SHAPE_REPRESENTATION('',{links(shape)},{rc})")
    add(f"SHAPE_DEFINITION_REPRESENTATION({pds},{rep})")
    with path.open('x',encoding='ascii') as s:
        s.write("ISO-10303-21;\nHEADER;\nFILE_DESCRIPTION(('E04'),'2;1');\n"
                "FILE_NAME('e04.step','2026-12-26T00:00:00',('QA'),('QA'),'QA','QA','');\n"
                "FILE_SCHEMA(('AUTOMOTIVE_DESIGN'));\nENDSEC;\nDATA;\n")
        for i,row in enumerate(rows,1):
            s.write(f"#{i}={row};\n")
        s.write("ENDSEC;\nEND-ISO-10303-21;\n")


if __name__=='__main__':
    if len(sys.argv)!=2:
        raise SystemExit('Usage: python3 electronics.py NEW_FILE.step')
    write_step(Path(sys.argv[1]),enclosure())

