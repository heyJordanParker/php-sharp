import os,json,time,subprocess,base64,sys,tempfile,shutil
B=sys.argv[1]; T=sys.argv[2]
t0=time.time()
r3,w3=os.pipe(); r4,w4=os.pipe()
prof=tempfile.mkdtemp(dir=T)
def pre():
    a=os.dup(r3);b=os.dup(w4);os.dup2(a,3);os.dup2(b,4)
p=subprocess.Popen([B,'--headless','--remote-debugging-pipe','--no-sandbox','--user-data-dir='+prof,'--disable-gpu'],preexec_fn=pre,close_fds=False,stdout=subprocess.DEVNULL,stderr=subprocess.DEVNULL,start_new_session=True)
os.close(r3);os.close(w4)
buf=b'';n=0
def recv():
    global buf
    while b'\0' not in buf:
        d=os.read(r4,1<<20)
        if not d: raise SystemExit('closed')
        buf+=d
    m,buf=buf.split(b'\0',1); return json.loads(m)
ev=[]
def send(m,s=None,**k):
    global n;n+=1;i=n
    d={'id':i,'method':m,'params':k}
    if s:d['sessionId']=s
    os.write(w3,json.dumps(d).encode()+b'\0')
    while 1:
        r=recv()
        if r.get('id')==i:
            if 'error' in r: raise SystemExit(m+str(r['error']))
            return r['result']
        ev.append(r)
def wait(name,s):
    while 1:
        for e in ev:
            if e.get('method')==name and e.get('sessionId')==s: ev.remove(e);return
        ev.append(recv())
print(send('Browser.getVersion')['product'],'start %.0f ms'%((time.time()-t0)*1e3))
html='<h1 style="font:40px sans-serif">Order 4711</h1><p id=t></p><script>document.getElementById("t").textContent="Total "+(3*14)+" EUR"</script>'
def one(shot=False):
    t=time.time()
    c=send('Target.createBrowserContext')['browserContextId']
    tid=send('Target.createTarget',url='about:blank',browserContextId=c)['targetId']
    s=send('Target.attachToTarget',targetId=tid,flatten=True)['sessionId']
    send('Page.enable',s)
    f=send('Page.getFrameTree',s)['frameTree']['frame']['id']
    ev.clear(); send('Page.setDocumentContent',s,frameId=f,html=html); wait('Page.loadEventFired',s)
    txt=send('Runtime.evaluate',s,expression='document.body.innerText',returnByValue=True)['result']['value']
    png=base64.b64decode(send('Page.captureScreenshot',s,format='png')['data'])
    a=time.time()
    pdf=base64.b64decode(send('Page.printToPDF',s)['data'])
    b=time.time()
    if shot:
        open(T+'/shot.png','wb').write(png);open(T+'/doc.pdf','wb').write(pdf);print(repr(txt),len(png),len(pdf),pdf[:5])
    return c,(a-t)*1e3,(b-a)*1e3
def mem():
    o=subprocess.run(['ps','-axo','pgid,rss'],capture_output=True,text=True).stdout.split('\n')[1:]
    return sum(int(l.split()[1]) for l in o if l.split() and int(l.split()[0])==p.pid)/1024
c,a,b=one(True);print('first page %.0f ms, pdf %.0f ms'%(a,b))
R=[]
for i in range(20):
    c2,a,b=one();R.append((a,b));send('Target.disposeBrowserContext',browserContextId=c2)
R.sort();print('median open+draw+screenshot %.0f ms, pdf %.0f'%(R[10][0],sorted(x[1] for x in R)[10]))
print('rss one page MB %.0f'%mem())
for i in range(10): one()
print('rss 11 open pages MB %.0f'%mem())
send('Browser.close');p.wait(10);shutil.rmtree(prof,ignore_errors=True)
