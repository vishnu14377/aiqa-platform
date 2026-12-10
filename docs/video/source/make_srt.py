import json, re
N=json.load(open('narration.json')); D=json.load(open('audio/durations.json')); M=json.load(open('marks.json'))
def chunks(text, maxlen=70):
    parts=re.split(r'(?<=[.?!:,])\s+', text); out=[]; cur=''
    for p in parts:
        if cur and len(cur)+1+len(p)>maxlen: out.append(cur); cur=p
        else: cur=(cur+' '+p).strip()
    if cur: out.append(cur)
    return out
def ts(t):
    h=int(t//3600); m=int(t%3600//60); s=t%60
    return f"{h:02d}:{m:02d}:{int(s):02d},{int(round((s-int(s))*1000)):03d}".replace(",1000",",999")
cues=[]
for k,text in N.items():
    t0=M[k]; dur=D[k]; pos=0
    cs=chunks(text)
    for i,c in enumerate(cs):
        st=text.index(c,pos); en=st+len(c); pos=en
        a=t0+0.15+st/len(text)*(dur-0.55); b=t0+0.15+en/len(text)*(dur-0.55)+0.25
        cues.append([a,b,c])
for i in range(len(cues)-1): cues[i][1]=min(cues[i][1], cues[i+1][0]-0.05)
lines=[f"{i+1}\n{ts(a)} --> {ts(b)}\n{c}\n" for i,(a,b,c) in enumerate(cues)]; n=len(cues)+1
open('captions.srt','w').write("\n".join(lines)); print(n-1,'cues')
