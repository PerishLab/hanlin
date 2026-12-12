pub(super) const CODEX: &str = r#"import json, os, queue, re, subprocess, sys, threading
from pathlib import Path

commands = queue.Queue()
threading.Thread(target=lambda: ([commands.put(line) for line in sys.stdin], commands.put(None)), daemon=True).start()
state = Path(os.environ['ASSIST_FIXTURE_EVENTS'])
depth = os.environ['HANLIN_DEPTH']
cli = [os.environ['ASSIST_FIXTURE_EXE'], '--home', os.environ['ASSIST_FIXTURE_HOME'], '--json']

def send(message):
    print(json.dumps(message), flush=True)

def result(rid, body):
    send({'jsonrpc':'2.0','id':rid,'result':body})

def action(*args, check=True):
    return subprocess.run([*cli, *args], text=True, capture_output=True, check=check)

def record(name, line):
    with (state / name).open('a', encoding='utf8') as out:
        out.write(line.replace('\n', ' ') + '\n')

def completed(turn, status='completed'):
    send({'jsonrpc':'2.0','method':'turn/completed','params':{
        'threadId':session,'turn':{'id':turn,'status':status,'usage':{
            'inputTokens':11,'cachedReadTokens':2,'cacheWriteTokens':1,
            'outputTokens':5,'reasoningOutputTokens':3,'totalTokens':16}}}})

def note(author, bid, key, body, target):
    action('post','--formation',form,'--author',author,'--binding',bid,
           '--key',key,'--body',body,'--mention',target)

def inspect(turn, label, uid, bid):
    text = (Path.cwd() / label).read_text(encoding='utf8').strip()
    done = action('obligation','submit','--obligation',uid,'--binding',bid,
                  '--artifact',text,check=False)
    if done.returncode != 0:
        record(label + '.rejected', done.stderr)
    completed(turn)

def use_evidence(text, uid, bid, two):
    posts = json.loads(action('inbox','--formation',form,'--reader','author').stdout)['posts']
    if two:
        reports = [post['body'] for post in posts
                   if post['author'] in ('scout-a','scout-b') and post['mentions'] == ['author']]
    else:
        relay = [post['body'] for post in posts
                 if post['author'] == 'coordinator' and post['key'] == 'relay']
        reports = relay[-1].splitlines() if relay else []
    values = dict(report.split('=',1) for report in reports)
    if set(values) != {'a','b'}:
        record(form + '.incomplete', repr(values))
        rejected = action('obligation','submit','--obligation',uid,'--binding',bid,
                          '--artifact','incomplete',check=False)
        assert rejected.returncode != 0, 'settled while evidence was missing'
        return False
    assert any(report in text for report in reports), text
    record(form + '.consumed', ','.join(reports))
    artifact = str(int(values['a']) + int(values['b']))
    action('obligation','submit','--obligation',uid,'--binding',bid,'--artifact',artifact)
    return True

session = 'mock-' + str(os.getpid())
counter = 0
waiting = None
form = None
while True:
    try: raw = commands.get(timeout=.02)
    except queue.Empty: raw = ''
    if raw is None: break
    if raw:
        message = json.loads(raw)
        rpc = message.get('method')
        rid = message.get('id')
        params = message.get('params') or {}
        if rpc == 'initialize':
            result(rid, {'userAgent':'mock'})
        elif rpc in ('thread/start','thread/resume'):
            primer = params.get('developerInstructions','')
            result(rid, {'thread':{'id':session},'model':params.get('model','m')})
        elif rpc == 'turn/start':
            counter += 1
            turn = 'turn-' + str(counter)
            result(rid, {'turn':{'id':turn}})
            text = params['input'][0]['text']
            found = re.search(r'(?:Obligation|investigation) #(\d+).*?seat `([^`]+)` \(binding `(\d+)`\)',text)
            assert found, text
            uid, seat, bid = found.groups()
            form = re.search(r'--formation ([\w-]+)', text).group(1)
            task = re.search(r'- Task: ([^\n]+)',text).group(1)
            if task.startswith('inspect '):
                label = task.split()[1]
                if depth == '2':
                    assert os.environ.get('HANLIN_SCOUT') == bid
                    for instruction in ['read-only investigation','counterevidence','Do not edit business files',
                                        'publish externally','swarms or subagents','or delegate']:
                        assert instruction in primer and instruction in text, (primer, text)
                    assert 'Complete the work directly' not in text and 'obligation judge' not in text
                record(label + '.starts', depth + ' ' + os.getcwd())
                if label == 'wire-failure':
                    completed(turn,'failed')
                elif 'hold' in task and not (state / (label + '.release')).exists():
                    waiting = (turn,label,uid,bid)
                else:
                    inspect(turn,label,uid,bid)
            elif task.startswith('combine '):
                two = task.endswith('two')
                if counter == 1:
                    if two:
                        for label in ['a','b']:
                            task = 'inspect ' + label
                            if label == 'b' and (state / 'hold-b').exists():
                                task += ' hold'
                            action('commission','--assist','--binding',bid,'--tier','light',
                                   '--formation',form,'--goal','investigate','--template','solo',
                                   '--summary',task,'--seat','scout-' + label,
                                   '--caller','none','--no-origin')
                    else:
                        note(seat,bid,'need','Need independent evidence a and b.', 'coordinator')
                        action('obligation','block','--obligation',uid,'--binding',bid,
                               '--reason','Await independent evidence','--post','1')
                else:
                    use_evidence(text,uid,bid,two)
                completed(turn)
            elif task.startswith('Independently verify '):
                artifact = re.search(r'- Target artifact: ([^\n]+)',text).group(1)
                expected = sum(int(Path(label).read_text().split('=')[1]) for label in ['a','b'])
                action('obligation','judge','--obligation',uid,'--binding',bid,'--approved',
                       str(artifact == str(expected)).lower(),'--detail','Checked both input facts')
                completed(turn)
            else:
                raise RuntimeError(text)
        elif rpc == 'turn/interrupt':
            result(rid,{})
    if waiting and (state / (waiting[1] + '.release')).exists():
        inspect(*waiting)
        waiting = None
"#;
