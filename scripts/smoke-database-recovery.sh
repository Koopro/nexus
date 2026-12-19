#!/bin/bash
# Test only on disposable Docker. All stacks, accounts, databases and volumes are synthetic.
set -euo pipefail
cd "$(dirname "$0")/.."
docker info >/dev/null
test -x agent/target/debug/nexus
tmp=$(mktemp -d)
prefix="nexusrecovery$(printf '%s' "${tmp##*.}" | tr '[:upper:]' '[:lower:]')"
pid=
cleanup() {
  test -z "$pid" || kill "$pid" 2>/dev/null || true
  for engine in postgresql mongodb; do
    for kind in recovered source; do
      if [ -f "$tmp/$engine-$kind.yaml" ]; then
        dc unpause db >/dev/null 2>&1 || true
        dc down --volumes --remove-orphans >/dev/null 2>&1 || true
      fi
    done
    docker volume rm "${prefix}${engine}trial" >/dev/null 2>&1 || true
  done
  rm -r -- "$tmp"
}
trap cleanup EXIT
node --input-type=module - "$tmp" "$prefix" <<'JS'
import { writeFileSync } from 'node:fs'
import { databaseCompose } from './panel/app/utils/databaseTemplates.ts'
for(const engine of ['postgresql','mongodb']) {
  const file=databaseCompose(engine)
  writeFileSync(`${process.argv[2]}/${engine}-source.yaml`,file)
  writeFileSync(`${process.argv[2]}/${engine}-recovered.yaml`,file.replace('  data:\n',`  data:\n    name: ${process.argv[3]}${engine}trial\n    external: true\n`))
}
JS
dc() { docker compose -p "$prefix$engine$kind" -f "$tmp/$engine-$kind.yaml" "$@"; }
pg() {
  dc exec -T db bash -euc '
    PGPASSWORD=$(cat "$POSTGRES_PASSWORD_FILE")
    export PGPASSWORD
    exec psql -X -qwAt -h 127.0.0.1 -U nexus_admin -d app -v ON_ERROR_STOP=1 -c "$1"
  ' -- "$1"
}
mongo() {
  dc exec -T db mongosh --norc --quiet --host 127.0.0.1 --eval "
    const admin=db.getSiblingDB('admin');
    admin.auth('nexus_admin', require('node:fs').readFileSync('/data/db/.nexus-admin-password','utf8'));
    const table=db.getSiblingDB('app').notes;
    $1"
}
for engine in postgresql mongodb; do
  kind=source
  dc up -d --wait --wait-timeout 180
  case "$engine" in
    postgresql) pg "CREATE TABLE notes (id int PRIMARY KEY, title text); INSERT INTO notes VALUES(1,'synthetic recovery');" >/dev/null ;;
    mongodb) mongo "table.insertOne({_id:1,title:'synthetic recovery'});" >/dev/null ;;
  esac
done
mkdir -p "$tmp/data" "$tmp/archives"
cat > "$tmp/nexus.toml" <<CONF
listen = "127.0.0.1:19874"
data_dir = "$tmp/data"
agent_token = "synthetic-only-recovery-smoke-fixture"
[features]
restore_drill = true
[panel]
enabled = true
[discovery]
enabled = false
[update]
check = false
allow_remote = false
CONF
agent/target/debug/nexus --config "$tmp/nexus.toml" serve >"$tmp/hub.log" 2>&1 &
pid=$!
node --input-type=module - "$tmp" "$prefix" <<'JS'
import assert from 'node:assert/strict'
import { readFile } from 'node:fs/promises'
import { execFileSync } from 'node:child_process'
import { setTimeout as sleep } from 'node:timers/promises'
const [tmp,prefix]=process.argv.slice(2)
const url='http://127.0.0.1:19874'
for (let i=0;i<60;i++) {
  if(await fetch(url+'/api/setup').then(r=>r.ok).catch(()=>false)) break
  await sleep(250)
}
const code=(await readFile(tmp+'/data/setup-code','utf8')).trim()
const login=await fetch(url+'/api/setup/password',{method:'POST',headers:{Origin:url,'Content-Type':'application/json'},body:JSON.stringify({code,username:'admin',password:'Disposable recovery test only 83!'})})
assert.equal(login.status,200)
const Cookie=login.headers.get('set-cookie').split(';',1)[0]
async function request(path,method='GET',body) {
  const r=await fetch(url+path,{method,headers:{Origin:url,Cookie,'Content-Type':'application/json'},...(body?{body:JSON.stringify(body)}:{})})
  const v=await r.json()
  assert.equal(r.status,200,JSON.stringify(v))
  return v
}
async function job(id,want) {
  for(let i=0;i<1000;i++){
    const j=await request('/api/nodes/local/jobs/'+id)
    if(j.state==='ok'||j.state==='failed'){
      assert.equal(j.state,want,JSON.stringify(j))
      return j
    }
    await sleep(200)
  }
  throw Error('Job timed out')
}
for(const engine of ['postgresql','mongodb']){
  const name=prefix+engine+'source_data',target=prefix+engine+'trial'
  const project=prefix+engine+'source'
  const dc=(...args)=>execFileSync('docker',['compose','-p',project,'-f',tmp+'/'+engine+'-source.yaml',...args],{encoding:'utf8'}).trim()
  const plan=await request('/api/backups','POST',{name:engine,items:[{kind:'volume',name}],node:'local',
    destination:{type:'local',path:tmp+'/archives'},schedule:{mode:'off'},max_age_hours:24,stop_containers:true})
  const path='/api/backups/'+plan.id
  const started=await request(path+'/run','POST')
  const good=await job(started.job,'ok')
  assert.match(JSON.stringify(good),/Started .* again/)
  let detail
  for(let i=0;i<20;i++) { detail=await request(path); if(detail.last_success) break; await sleep(100) }
  assert.ok(detail.last_success)
  const archive=detail.last.file
  const lastSuccess=detail.last_success
  const recovered=await request(path+'/restore','POST',{file:archive,stop_containers:true,items:[{kind:'volume',name,target:' '+target+' '}]})
  await job(recovered.job,'ok')
  assert.ok(dc('ps','-q','db'))
  const ids = (...args) => execFileSync('docker',args,{encoding:'utf8'}).trim().split('\n').filter(Boolean).sort()
  const resources = () => ({
    containers: ids('ps','-aq','--filter','label=dev.koopro.nexus.restore-drill'),
    volumes: ids('volume','ls','-q','--filter','label=dev.koopro.nexus.restore-drill'),
  })
  const before=resources()
  const offer=await request(path+'/archives')
  assert.deepEqual(offer.archives.find(a=>a.name===archive).drill_volumes,[name])
  const payload={file:archive,volume:name,engine,database:'app',collection:'notes'}
  const beforeSource=dc('ps','-q','db')
  const goodDrill=await job((await request(path+'/restore-drill','POST',payload)).job,'ok')
  assert.deepEqual(goodDrill.result,{restored:true,verified:true,cleanup:true,status:'verified',resource:null})
  assert.deepEqual(resources(),before,'temporary resources must be removed after success')
  const badDrill=await job((await request(path+'/restore-drill','POST',{...payload,collection:'not_present'})).job,'failed')
  assert.deepEqual(badDrill.result,{restored:true,verified:false,cleanup:true,status:'unverified',resource:null})
  assert.deepEqual(resources(),before,'temporary resources must be removed after a failed sample check')
  assert.equal(dc('ps','-q','db'),beforeSource,'the live source container must not be replaced or stopped')
  detail=await request(path)
  assert.equal(detail.last_success,lastSuccess,'a test is not a new successful backup')
  assert.equal(detail.history.length,1)
  const denied=await fetch(url+path+'/restore-drill',{method:'POST',headers:{Origin:url,Cookie,'Content-Type':'application/json'},
    body:JSON.stringify({...payload,volume:target})})
  assert.equal(denied.status,400,'only an exact volume saved by this plan may be selected')
  console.log(engine+': restore drill verified a sample, reported a missing sample and cleaned up both tests.')


  // A deliberately paused synthetic container must block copying and leave last success alone.
  dc('pause','db')
  try {
    const bad=await request(path+'/run','POST')
    const failed=await job(bad.job,'failed')
    assert.match(JSON.stringify(failed),/shutdown was not confirmed|uncertain Docker state/i)
    for(let i=0;i<20;i++) { detail=await request(path); if(detail.last?.ok===false) break; await sleep(100) }
    assert.equal(detail.last.ok,false)
    assert.equal(detail.last_success,lastSuccess)
    assert.equal(detail.history.filter(r=>r.ok).length,1)
    const blockedRestore=await request(path+'/restore','POST',{file:archive,stop_containers:true,items:[{kind:'volume',name,target:' '+name+' '}]})
    const restoreFailed=await job(blockedRestore.job,'failed')
    assert.match(JSON.stringify(restoreFailed),/shutdown was not confirmed|uncertain Docker state/i)
  } finally { dc('unpause','db'); }
  console.log(engine+': requested stop, backup and restart completed; paused container blocked and did not advance backup freshness.')
}
JS
check_record() {
  case "$engine" in
    postgresql) test "$(pg 'SELECT title FROM notes WHERE id=1')" = 'synthetic recovery' ;;
    mongodb) mongo "quit(table.findOne({_id:1})?.title==='synthetic recovery'?0:1)" >/dev/null ;;
  esac
}
for engine in postgresql mongodb; do
  kind=recovered
  dc up -d --wait --wait-timeout 180
  check_record
  kind=source
  # The deliberate pause can leave Docker's health counter briefly unhealthy. Do not
  # recreate the source to clear it: a direct DB login and record read are the assertion.
  for attempt in $(seq 1 12); do
    if check_record; then break; fi
    if [ "$attempt" -eq 12 ]; then exit 1; fi
    sleep 2
  done
  echo "$engine: a new recovered volume and the original both accepted their credentials and contain the expected record."
done
