try {
  const d = new Mongo('mongodb://127.0.0.1:27017/?directConnection=true&serverSelectionTimeoutMS=2500').getDB(q.database);
  d.auth(q.username, q.password);
  const roles = d.runCommand({ connectionStatus: 1, showPrivileges: true }).authInfo.authenticatedUserPrivileges;
  if (!roles.length || roles.some(p => p.resource.db !== q.database || p.actions.some(a => !['find','update','listCollections'].includes(a)))) quit(2);
  const op = q.op;
  let result;
  const encode = v => EJSON.stringify(v,{relaxed:false});
  if (op.kind === 'list') {
    const infos = d.getCollectionInfos({type:'collection'}, true, true);
    result = {objects:infos.slice(0,200).map(info=>({schema:q.database,name:info.name}))};
  } else {
    const coll = d.getCollection(op.table);
    if (op.kind === 'rows') {
      result = {rows:coll.find().sort({_id:1}).skip(op.offset).limit(op.limit).maxTimeMS(3500).toArray().map(row=>({
        key:'_id',id:encode(row._id),fields:Object.fromEntries(Object.entries(row).map(([k,v])=>[k,encode(v)]))
      }))};
    } else {
      const expected = EJSON.parse(op.before,{relaxed:false});
      const next = EJSON.parse(op.after,{relaxed:false});
      const filter = {_id: {$eq:EJSON.parse(op.id,{relaxed:false})}, [op.field]:{$exists:true},
        $expr:{$eq:['$'+op.field,{$literal:expected}]}};
      const updated = d.runCommand({update:op.table, updates:[{q:filter,u:{$set:{[op.field]:next}},multi:false,upsert:false}],maxTimeMS:3500});
      if (updated.ok !== 1 || updated.writeErrors?.length || updated.writeConcernError) quit(2);
      result={conflict:updated.n!==1};
    }
  }
  print(JSON.stringify(result));
} catch (_) {
  quit(2);
}
