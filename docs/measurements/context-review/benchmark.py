import json
import subprocess
import time
import urllib.request
import pathlib
import statistics
root = pathlib.Path.home() / 'Library/Application Support/Xiaoqiu/Qwen3'
work = pathlib.Path(__file__).resolve().parent
# Each prompt is the sentence following the candidate. Counterbalanced gold positions.
pairs = [
 ('我明天要去长沙。','我明天要去超市。','高铁票已经买好了。','我想买点牛奶和面包。'),
 ('我最近在学英语。','我最近在学音乐。','每天早上都要背二十个单词。','现在已经能弹钢琴了。'),
 ('我们下午去医院。','我们下午去影院。','医生说该去复查了。','我已经买好电影票了。'),
 ('我快到剧场了。','我快到机场了。','还有十分钟就要开演了。','航班推迟了两个小时。'),
 ('她是一名老师。','她是一名律师。','她每晚都要批改作业。','她明天要出庭为被告辩护。'),
 ('我的电脑出问题了。','我的大脑出问题了。','重装系统也没用。','医生让我去做个脑部检查。'),
 ('我晚上要参加一个会议。','我晚上要参加一个婚宴。','各部门都要汇报季度业绩。','我得先给新郎新娘准备红包。'),
 ('我家附近新建了一座公园。','我家附近新建了一座公寓。','现在每天都有人去那儿散步赏花。','一居室的月租要五千块。'),
]
samples = [(follower,(a,b),gold) for a,b,u,v in pairs for gold,follower in enumerate((u,v))]
samples = [samples[i] for i in (1,2,5,6,8,11,12,15,0,3,4,7,9,10,13,14)]
opener = urllib.request.build_opener(urllib.request.ProxyHandler({}))
def clef(text,docs):
    body = {'state':text, 'questions':{'prior':{'type':'choice','instructions':'这段文字是下一句。根据它的语义，选择与它衔接最自然、最连贯的前一句。','criteria':{'A':docs[0],'B':docs[1]}}}}
    req = urllib.request.Request('http://127.0.0.1:18246/v1/decisions',data=json.dumps(body,ensure_ascii=False).encode(),headers={'Content-Type':'application/json'})
    with opener.open(req,timeout=185) as r:
        result=json.load(r)
    return result['answers']['prior']
def qwen(text,docs):
    proc.stdin.write(json.dumps([[text,docs]],ensure_ascii=False)+'\n')
    proc.stdin.flush()
    return json.loads(proc.stdout.readline())[0]
def timed(func,*args):
    start=time.perf_counter()
    out=func(*args)
    return out,round(1000*(time.perf_counter()-start),3)
warmup=('刚才一阵雷声。',('外面快下雨了。','他们在游泳。'))
print('Clef warmup',timed(clef,*warmup),flush=True)
proc=subprocess.Popen([str(root/'venv/bin/python'),'-I','-B',str(work.parents[2]/'tools/review/rerank.py'),str(root/'model')],stdin=subprocess.PIPE,stdout=subprocess.PIPE,text=True)
print('Qwen warmup',timed(qwen,*warmup),flush=True)
data=[]
for idx,(text,docs,gold) in enumerate(samples):
    scores,qtime=timed(qwen,text,docs)
    result,ctime=timed(clef,text,docs)
    reverse,rtime=timed(clef,text,docs[::-1])
    qwin=0 if scores[0]>scores[1] else 1 if scores[1]>scores[0] else -1
    cwin=['A','B'].index(result['choice'])
    rwin=1-['A','B'].index(reverse['choice'])
    row=dict(text=text,docs=docs,gold=gold,qwin=qwin,cwin=cwin,rwin=rwin,qtime=qtime,ctime=ctime,rtime=rtime,scores=scores,result=result,reverse=reverse)
    print(idx+1,text,'gold,q,c,r',gold,qwin,cwin,rwin,'ms',qtime,ctime,rtime,flush=True)
    data.append(row)
    (work/'results.json').write_text(json.dumps(data,ensure_ascii=False,indent=2))
proc.stdin.close()
proc.wait()
for mode in ['q','c','r']:
    times=[row[mode+'time'] for row in data]
    print(mode,'correct',sum(row[mode+'win']==row['gold'] for row in data),'avg',round(statistics.mean(times),2),'median',round(statistics.median(times),2),'min',min(times),'max',max(times))
print('order consistent',sum(row['cwin']==row['rwin'] for row in data),'stable correct',sum(row['cwin']==row['rwin']==row['gold'] for row in data))
