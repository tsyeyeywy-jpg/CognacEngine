# Static, subset instances of the OFL fonts the F9 monitor draws with.
from fontTools.ttLib import TTFont
from fontTools.varLib import instancer
from fontTools import subset
from fontTools.pens.ttGlyphPen import TTGlyphPen
from fontTools.pens.recordingPen import DecomposingRecordingPen
import os, sys
OUT=sys.argv[1]; os.makedirs(OUT,exist_ok=True)
LATIN=list(range(0x20,0x7f))+[0xA0,0xB0,0xB7,0xD7,0x2013,0x2014,0x2026,0x2192,0x2190,0x2191,0x2193,0x2212]
CYR=list(range(0x410,0x450))+[0x401,0x451]
def sub(f,chars):
    o=subset.Options(); o.layout_features=[]; o.hinting=False; o.name_IDs=[0,1,2,3,4,5,6,13,14]; o.notdef_outline=True; o.drop_tables+=['DSIG','GSUB','GPOS','GDEF','STAT','MVAR','avar','HVAR','meta']
    s=subset.Subsetter(o); s.populate(unicodes=chars); s.subset(f)
def rename(f,family):
    for r in f['name'].names:
        if r.nameID in(1,4,16): r.string=family
        elif r.nameID==6: r.string=family.replace(' ','')
        elif r.nameID==3: r.string=family+' static subset'
def widen(f,k):
    g=f['glyf']; h=f['hmtx']
    for n in f.getGlyphOrder():
        c=g[n]
        if c.isComposite():
            for p in c.components: p.x=round(p.x*k)
        elif c.numberOfContours>0:
            c.coordinates.scale((k,1)); c.coordinates.toInt(); c.recalcBounds(g)
        w,l=h[n]; h[n]=(round(w*k),round(l*k))
def tabular_with_foot(f,tight=0):
    gs=f.getGlyphSet(); cm=f.getBestCmap(); g=f['glyf']; h=f['hmtx']
    digits=[cm[c] for c in range(0x30,0x3a)]; cell=max(h[d][0] for d in digits)-tight
    # the bar of the seven gives the weight of a horizontal stroke
    from fontTools.pens.areaPen import AreaPen
    one=cm[0x31]; two=cm[0x32]; one_g=g[one]
    pts=[p for p,_ in [(c,0) for c in g[one].getCoordinates(g)[0]]]
    base=[p[0] for p in pts if p[1]==min(q[1] for q in pts)]; left,right=min(base),max(base)
    ys=sorted({p[1] for p in g[two].getCoordinates(g)[0]}); bar=[y for y in ys if y>0][0]
    b2=g[two]; lsb,rsb=b2.xMin,h[two][0]-b2.xMax
    centre=(left+right)/2; half=(b2.xMax-b2.xMin)/2*1.0
    from fontTools.pens.boundsPen import BoundsPen
    rec=DecomposingRecordingPen(gs); gs[one].draw(rec); pen=TTGlyphPen(None)
    ox=cell/2-centre+0  # the stem sits a little right of the middle, as drawn in the reference
    shift=round(cell*0.035)
    from fontTools.pens.transformPen import TransformPen
    rec.replay(TransformPen(pen,(1,0,0,1,ox+shift,0)))
    x0=round(cell/2-half); x1=round(cell/2+half)
    # same direction as the outer contours of a TrueType glyph: clockwise
    pen.moveTo((x0,0)); pen.lineTo((x0,bar)); pen.lineTo((x1,bar)); pen.lineTo((x1,0)); pen.closePath()
    g[one]=pen.glyph(); g[one].recalcBounds(g); h[one]=(cell,g[one].xMin)
    for d in digits:
        if d==one: continue
        w,l=h[d]; dx=round((cell-w)/2)
        if dx:
            c=g[d]; co=c.coordinates; co.translate((dx,0)); c.recalcBounds(g); h[d]=(cell,c.xMin)
def make(src,axes,chars,name,out,fix=None):
    f=TTFont('dl/'+src+'.ttf'); f=instancer.instantiateVariableFont(f,axes,inplace=False)
    if fix=='geist0':
        cm=[t for t in f['cmap'].tables if t.isUnicode()]
        for t in cm: t.cmap[0x30]='zero.ss09'
    if fix=='tab':
        for d in range(0x30,0x3a):
            pass
        if 'eavy' in name: widen(f,1.07)
        tabular_with_foot(f, 26 if 'eavy' in name else 0)
    sub(f,chars); rename(f,name); f.save(os.path.join(OUT,out)); print(out,os.path.getsize(os.path.join(OUT,out)))
make('WixText',{'wght':520},LATIN+CYR,'Cognac Monitor Text','monitor-text.ttf','tab')
make('WixText',{'wght':610},LATIN+CYR,'Cognac Monitor Medium','monitor-medium.ttf','tab')
make('WixText',{'wght':720},LATIN+CYR,'Cognac Monitor Bold','monitor-bold.ttf','tab')
make('WixText',{'wght':800},LATIN,'Cognac Monitor Heavy','monitor-heavy.ttf','tab')
make('Archivo',{'wght':800,'wdth':125},[ord(c) for c in 'COGNA COGNAC'],'Cognac Monitor Logo','monitor-logo.ttf')
make('GeistMono',{'wght':510},LATIN+CYR,'Cognac Monitor Mono','monitor-mono.ttf','geist0')
