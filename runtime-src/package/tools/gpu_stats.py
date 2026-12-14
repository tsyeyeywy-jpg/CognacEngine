from pathlib import Path
import csv,sys,re,math,statistics as st
from collections import Counter
def stat(a):
 if not a:return
 t=sorted(r['interval_us']/1000 for r in a)
 n=len(t)
 p=lambda v:t[math.ceil(n*v)-1]
 print(n,'duration FPS 1%low median p95 p99 max',*[round(x,3) for x in (sum(t)/1000,1000/st.mean(t),1000/st.mean(t[-math.ceil(n/100):]),st.median(t),p(.95),p(.99),t[-1])])
 print('>50 100 150ms',*[sum(x>v for x in t) for v in (50,100,150)],'avg draws prep_us gpuwait_us faults',*[round(st.mean(r[k] for r in a)) for k in ['draws','prep_us','gpu_wait_us','faults']],'sum waits_us drops translates firstbind',*[sum(r.get(k,0) for r in a) for k in ['pipeline_wait_us','dropped','translated','first_binds']])
 for lo,hi in ((0,3000),(3000,10000),(10000,1e10)):
  u=[r['interval_us']/1000 for r in a if lo<=r['faults']<hi]
  if u:print(f'faults>={lo}: n={len(u)} median={st.median(u):.2f} max={max(u):.2f}')
def report(d,mode='all'):
 print(d.name)
 print("World proxy: >=3000 draws. Low FPS = inverse mean of worst ceil(1%) intervals. GPU phases are reported only for timed intervals with >=3000 average draws.")
 log=re.sub(r'\x1b\[[0-9;]*m','',(d/'play.log').read_text(encoding='utf-8',errors='replace'))
 draws=0; mem=[]; by=Counter(); coverage=Counter(); n=0;total=0; busy=[]; snaps=[]
 for line in log.splitlines():
  m=re.search(r'(\d+) draws/frame;.*?card about (\d+)% busy',line)
  if m:
   draws=int(m[1])
   if draws>=3000:busy.append(int(m[2]))
  m=re.search(r"card memory, the system's count: the card's own in use (\d+) MB of a budget of (\d+) MB, the PC's shared with the card in use (\d+) MB",line)
  if m and draws>=3000:mem.append(tuple(map(int,m.groups())))
  m=re.search(r"session watch .*?minute (\d+).*?card's own in use (\d+).*?its budget (\d+).*?kept mip textures \(of the streamed\) (\d+).*?process's commit (\d+).*?graphics pipelines kept (\d+)",line)
  if m:snaps.append(tuple(map(int,m.groups())))
  m=re.search(r"by the title's render phase .+?graphics queue, per frame over (\d+) frames: ([\d.]+) ms of its lists",line)
  if m and draws>=3000:
   f=int(m[1]);n+=f;total+=f*float(m[2])
   for name,ms in re.findall(r'(phase \d+(?:: [^;()]+?)?) ([\d.]+) \(',line):
    by[name]+=f*float(ms);coverage[name]+=f
 if mem:print('samples, local max, min margin, shared max, busy range',len(mem),max(mem),min(y-x for x,y,z in mem),max(z for x,y,z in mem),min(busy),max(busy))
 if snaps: print('minute,local,budget,kept,commit,PSO',snaps[::10],snaps[-1])
 if n:print('GPU frames, ms',n,round(total/n,2),[(k,round(v/n,2),coverage[k]) for k,v in by.most_common(10)])
 events=['fault activity frame','storage worker slow request','storage worker slow file read','placed heap 128 MiB','world load: prepared','fault sites frame']
 for key in events:
  vals=[l for l in log.splitlines() if key in l]
  if vals:
   print(key,len(vals))
   for l in vals[-3:]:print(l[:390])
 rows=re.findall(r'mip interval \[.*?\] \[([\d, ]+)\], empty lists avoided (\d+)',log)
 if rows:
  print('mip totals [requested B, saved B, live hits, retained hits, misses, copied subresources, retired cache B, superseded, empty lists avoided]',list(map(sum,zip(*[list(map(int,a.split(',')))+[int(b)] for a,b in rows]))))
 if mode=='memory':return
 a=[{k:int(v or 0) for k,v in row.items()} for row in csv.DictReader(open(d/'frames.csv'))]
 b=[r for r in a if r['draws']>=3000]
 if mode=='before':b=[r for r in b if 100<=(r['t_us']-a[-1]['t_us'])/1e6+222<190]
 if b:
  print('bounds',b[0]['t_us'],b[-1]['t_us'])
  stat(b)
  print('slowest',sorted(b,key=lambda x:x['interval_us'])[-1])
  if mode=='recent' or mode=='all':
   start=max([r['t_us'] for r in a if r['draws']<3000 and r['t_us']<b[-1]['t_us']-10000000]or[0])
   print('world samples after',start)
   stat([r for r in b if r['t_us']>start])
   print('slowest 4',[(r['frame'],r['t_us'],r['interval_us'],r['faults']) for r in sorted(b,key=lambda x:x['interval_us'])[-4:]])
if __name__=='__main__':
 report(Path(sys.argv[1]))
