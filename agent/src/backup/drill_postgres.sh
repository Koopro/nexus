export LC_ALL=C PGAPPNAME=nexus-restore-drill PGCONNECT_TIMEOUT=2
export PGPASSWORD
PGPASSWORD="$(cat /var/lib/postgresql/data/.nexus-admin-password)"
secret='/var/lib/postgresql/data/.nexus-admin-password'
[ ! -L "$secret" ] && [ "${#PGPASSWORD}" -eq 64 ]
printf '%s\n' 'host all nexus_admin 127.0.0.1/32 scram-sha-256' >/tmp/nexus-hba
postgres -D /var/lib/postgresql/data/pgdata     -c config_file=/dev/null -c hba_file=/tmp/nexus-hba -c ident_file=/dev/null     -c listen_addresses=127.0.0.1 -c unix_socket_directories=     -c archive_mode=off -c shared_preload_libraries= -c ssl=off     -c shared_buffers=64MB -c max_connections=12     -c statement_timeout=3000 -c lock_timeout=1500     -c default_transaction_read_only=on >/dev/null 2>&1 &
dbpid=$!
trap 'kill -TERM "$dbpid" 2>/dev/null || true' EXIT
for ((i=0;i<35;i++)); do
    kill -0 "$dbpid" 2>/dev/null || exit 20
    if psql -X -qwAt -h 127.0.0.1 -U nexus_admin -d "$NEXUS_DATABASE" -c 'SELECT 1' >/dev/null 2>&1; then
        psql_exec=(psql -X -qwAt -h 127.0.0.1 -U nexus_admin -d "$NEXUS_DATABASE" -v ON_ERROR_STOP=1)
        table_ok="$("${psql_exec[@]}" -c "SELECT EXISTS(SELECT 1 FROM pg_catalog.pg_class c JOIN pg_catalog.pg_namespace n ON c.relnamespace=n.oid WHERE n.nspname='public' AND c.relname='$NEXUS_COLLECTION' AND c.relkind IN ('r','p'))" 2>/dev/null)"
        [ "$table_ok" = t ] || exit 20
        found="$("${psql_exec[@]}" -c "SELECT EXISTS(SELECT 1 FROM public.\"$NEXUS_COLLECTION\" LIMIT 1)" 2>/dev/null)"
        [ "$found" = t ] || exit 20
        exit 0
    fi
    sleep 1
done
exit 20
