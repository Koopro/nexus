#!/bin/bash
# Real API + private disposable Docker stacks. Never uses the operator's data or credentials.
set -euo pipefail
cd "$(dirname "$0")/.."
docker info >/dev/null
test -x agent/target/debug/nexus
tmp=$(mktemp -d)
prefix="nexusrecords$(printf '%s' "${tmp##*.}" | tr '[:upper:]' '[:lower:]')"
pid=
cleanup() {
  test -z "$pid" || kill "$pid" 2>/dev/null || true
  for engine in postgresql mongodb; do
    if [ -f "$tmp/$engine.yaml" ]; then
      docker compose -p "$prefix$engine" -f "$tmp/$engine.yaml" down --volumes --remove-orphans >/dev/null 2>&1 || true
    fi
  done
  rm -r -- "$tmp"
}
trap cleanup EXIT
node --input-type=module - "$tmp" <<'JS'
import { writeFileSync } from 'node:fs'
import { databaseCompose } from './panel/app/utils/databaseTemplates.ts'
for (const engine of ['postgresql','mongodb']) writeFileSync(`${process.argv[2]}/${engine}.yaml`, databaseCompose(engine))
JS
dc() { docker compose -p "$prefix$engine" -f "$tmp/$engine.yaml" "$@"; }
for engine in postgresql mongodb; do dc up -d --wait --wait-timeout 180; done
engine=postgresql
pg_id=$(dc ps -q db | xargs docker inspect --format '{{.Id}}')
dc exec -T db bash -euc 'PGPASSWORD=$(cat "$POSTGRES_PASSWORD_FILE") exec psql -X -qw -h 127.0.0.1 -U nexus_admin -d app -v ON_ERROR_STOP=1' <<'SQL'
CREATE TABLE notes (id integer PRIMARY KEY, title text NOT NULL);
INSERT INTO notes VALUES (1,'before'), (2,'untouched');
CREATE ROLE browser_user WITH LOGIN PASSWORD 'Synthetic-Fixture-Password-Only-42';
GRANT SELECT, UPDATE(title) ON notes TO browser_user;
SQL
engine=mongodb
mongo_id=$(dc ps -q db | xargs docker inspect --format '{{.Id}}')
dc exec -T db mongosh --norc --quiet --host 127.0.0.1 --eval '
 const admin=db.getSiblingDB("admin");
 admin.auth("nexus_admin",require("node:fs").readFileSync("/data/db/.nexus-admin-password","utf8"));
 const app=db.getSiblingDB("app");
 app.notes.insertMany([{_id:1,title:"before"},{_id:2,title:"untouched"}]);
 app.createRole({role:"browser_editor", privileges:[{resource:{db:"app",collection:"notes"},actions:["find","update"]}],roles:[]});
 app.createUser({user:"browser_user",pwd:"Synthetic-Fixture-Password-Only-42",roles:["browser_editor"]});' >/dev/null
mkdir -p "$tmp/data"
cat > "$tmp/nexus.toml" <<CONF
listen = "127.0.0.1:19871"
data_dir = "$tmp/data"
agent_token = "synthetic-only-bearer-fixture-0987654321"
[panel]
enabled = true
[features]
database_browser = true
[discovery]
enabled = false
[update]
check = false
allow_remote = false
CONF
agent/target/debug/nexus --config "$tmp/nexus.toml" serve >"$tmp/hub.log" 2>&1 &
pid=$!
if ! node --input-type=module - "$tmp" "$pg_id" "$mongo_id" <<'JS'
import assert from 'node:assert/strict'
import { readFile } from 'node:fs/promises'
import { setTimeout as sleep } from 'node:timers/promises'
const [tmp, pg, mongo] = process.argv.slice(2)
const url = 'http://127.0.0.1:19871';
for (let i=0;i<60;i++) {
  if (await fetch(url+'/api/setup').then(r=>r.ok).catch(()=>false)) break;
  await sleep(250);
}
const code = (await readFile(tmp+'/data/setup-code','utf8')).trim()
const login = await fetch(url+'/api/setup/password',{method:'POST',headers:{Origin:url,'Content-Type':'application/json'},body:JSON.stringify({code,username:'admin',password:'Disposable-panel-password-45!'})})
assert.equal(login.status,200,await (login.ok?Promise.resolve(''):login.text()))
const Cookie=login.headers.get('set-cookie').split(';',1)[0]
const route=id=>url+'/api/database-browser/'+id
const op=(id,operation,overrides={}, more={})=>fetch(route(id),{
 method:'POST',headers:{Cookie,Origin:url,'Content-Type':'application/json',...more},
 body:JSON.stringify({username:'browser_user',password:'Synthetic-Fixture-Password-Only-42',database:'app',operation,...overrides})
})
assert.equal((await op(pg,{kind:'list'},{},{Origin:'http://example.test'})).status,403)
assert.equal((await op(pg,{kind:'list'},{username:'nexus_admin'})).status,400)
const bearer=await fetch(url+'/api/database-browser',{headers:{Authorization:'Bearer synthetic-only-bearer-fixture-0987654321'}})
assert.equal(bearer.status,403)
for(const [id,schema,key] of [[pg,'public','id'],[mongo,'app','_id']]){
  const list=await op(id,{kind:'list'})
  assert.equal(list.status,200,await list.clone().text())
  assert.equal(list.headers.get('cache-control'),'no-store')
  assert.deepEqual((await list.json()).objects,[{schema,name:'notes'}])
  const rows=()=>op(id,{kind:'rows',schema,table:'notes',offset:0}).then(async(r)=>{
    assert.equal(r.status,200,await r.clone().text());return (await r.json()).rows
  })
  const before=await rows()
  assert.equal(before[0].fields.title,'"before"')
  assert.equal(before[0].key,key)
  const update={kind:'update',schema,table:'notes',key,field:'title',id:before[0].id,before:'"before"',after:'"edited"'}
  let r=await op(id,update)
  assert.equal(r.status,200,await r.clone().text())
  r=await op(id,update)
  assert.equal(r.status,409,await r.clone().text())
  assert.equal((await op(id,{...update,field:key})).status,400)
  const after=await rows()
  assert.equal(after[0].fields.title,'"edited"')
  assert.equal(after[1].fields.title,'"untouched"')
  console.log(schema+': list, browse, one-field edit, stale change blocked, key unchanged.')
}
JS
then
  echo "Browser smoke failed; see assertion and selected surface above." >&2
  exit 1
fi
