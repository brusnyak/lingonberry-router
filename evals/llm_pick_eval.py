#!/usr/bin/env python3
"""Report only: lexical shortlist recall and a model picking from it, via the local proxy.
Sends case text and skill descriptions to the model provider. Usage: llm_pick_eval.py <bin> <model>"""
import json,os,subprocess,sys,time,re,urllib.request,pathlib,concurrent.futures as cf
BIN=sys.argv[1]; MODEL=sys.argv[2]; N=30
cases=json.load(open('evals/real_cases.json'))
tok=pathlib.Path.home().joinpath('.lingonberry/proxy.token').read_text().strip()
env={**os.environ,"LINGONBERRY_NO_TELEMETRY":"1"}
def short(q):
    o=subprocess.run([BIN,"skills","search",q,"--limit",str(N)],capture_output=True,text=True,env=env).stdout
    return [(r["name"],r["description"][:160]) for r in json.loads(o)["results"]]
def ask(q,c):
    sys_p=("You select playbooks for a coding/business agent. From the list pick up to 3 that clearly help with the request, best first. "
      "Small talk, simple factual questions and trivial one-line edits need none. Reply with ONLY a JSON array of names, [] if none.")
    body={"model":MODEL,"temperature":0,"max_tokens":2000,"messages":[{"role":"system","content":sys_p},
      {"role":"user","content":"Request: "+q+"\n\nList:\n"+"\n".join(f"- {n}: {d}" for n,d in c)}]}
    rq=urllib.request.Request("http://127.0.0.1:8799/v1/chat/completions",json.dumps(body).encode(),{"Authorization":"Bearer "+tok,"Content-Type":"application/json"})
    t=time.time()
    try:
        txt=json.load(urllib.request.urlopen(rq,timeout=90))["choices"][0]["message"]["content"] or ""
        txt=re.sub(r"<think>.*?</think>","",txt,flags=re.S)
        m=re.findall(r"\[[^\[\]]*\]",txt); return json.loads(m[-1])[:3],time.time()-t,None
    except Exception as e: return None,time.time()-t,str(e)[:80]
S=[short(c["q"]) for c in cases]
rec={"pos":[0,0],"hold":[0,0]}
for c,s in zip(cases,S):
    if c["ok"]:
        k="hold" if c.get("holdout") else "pos"; rec[k][1]+=1; rec[k][0]+=any(n in c["ok"] for n,_ in s)
print("shortlist recall@%d"%N,rec)
with cf.ThreadPoolExecutor(3) as ex: R=list(ex.map(lambda a:ask(a[0]["q"],a[1]),zip(cases,S)))
r={"pos":[0,0],"hold":[0,0],"neg_false":[0,0]}; errs=[]; lat=[]
for c,(h,t,e) in zip(cases,R):
    if h is None: errs.append(e); continue
    lat.append(t); k="neg_false" if not c["ok"] else ("hold" if c.get("holdout") else "pos")
    r[k][1]+=1; r[k][0]+=bool(h) if not c["ok"] else any(n in c["ok"] for n in h)
lat.sort(); print(MODEL,r,"errors",len(errs),errs[:2],"p50 %.1fs"%(lat[len(lat)//2] if lat else 0))
