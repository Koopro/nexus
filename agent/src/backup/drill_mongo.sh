export LC_ALL=C
mongod --auth --bind_ip 127.0.0.1 --nounixsocket --noscripting     --dbpath /data/db/mongodb --wiredTigerCacheSizeGB 0.25 >/dev/null 2>&1 &
dbpid=$!
trap 'kill -TERM "$dbpid" 2>/dev/null || true' EXIT
for ((i=0;i<18;i++)); do
    kill -0 "$dbpid" 2>/dev/null || exit 20
    if timeout 4s mongosh --norc --quiet 'mongodb://127.0.0.1:27017/?serverSelectionTimeoutMS=1500' --eval '
        const password = require("node:fs").readFileSync("/data/db/.nexus-admin-password","utf8");
        const admin = db.getSiblingDB("admin");
        if (!/^[a-f0-9]{64}$/i.test(password) || admin.auth("nexus_admin", password).ok !== 1) quit(20);
        const database = db.getSiblingDB(process.env.NEXUS_DATABASE);
        const collection = process.env.NEXUS_COLLECTION;
        if (!database.getCollectionInfos({name: collection, type: "collection"}).length) quit(21);
        const sample = database.getCollection(collection).find({}, {_id: 1}).limit(1).maxTimeMS(3000).hasNext();
        quit(sample ? 0 : 21);
    ' >/dev/null 2>&1; then
        exit 0
    elif [ "$?" = 21 ]; then
        exit 20
    fi
    sleep 1
done
exit 20
