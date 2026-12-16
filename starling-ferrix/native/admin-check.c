// Called before the runtime opens its pools. Do not initialize a new
// database or silently replace a lost administrator identity.
int fx_admin_present(void){
    sqlite3 *db=NULL;
    sqlite3_stmt *stmt=NULL;
    int rc=sqlite3_open_v2("starling-data/userdata.db",&db,SQLITE_OPEN_READWRITE,NULL);
    if(!rc)rc=sqlite3_prepare_v2(db,
        "SELECT id FROM account WHERE server_id=1 AND id=0 AND length(password)>0 "
        "AND coalesce(length(cert_hash),0)=0",-1,&stmt,NULL);
    int ok=!rc && sqlite3_step(stmt)==SQLITE_ROW;
    sqlite3_finalize(stmt);
    return sqlite3_close(db)==SQLITE_OK && ok;
}
