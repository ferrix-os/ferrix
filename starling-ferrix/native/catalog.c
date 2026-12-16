// Single consumer under the std::fs volume mutex. Pathnames are UTF-8,
// absolute and normalized in the PAL. Unlinked handles keep their row
// until the last close or a restart. No SQLite extension or host I/O.
static sqlite3 *catalog;
static int run_sql(const char *sql) {
    return sqlite3_exec(catalog,sql,NULL,NULL,NULL);
}
static int catalog_init(void) {
    if (catalog) return SQLITE_OK;
    int rc=sqlite3_open_v2("fx-catalog.db",&catalog,SQLITE_OPEN_READWRITE|SQLITE_OPEN_CREATE,NULL);
    if (!rc) rc=run_sql("PRAGMA synchronous=FULL;PRAGMA journal_mode=DELETE;"
        "CREATE TABLE IF NOT EXISTS files(id INTEGER PRIMARY KEY,name TEXT UNIQUE,"
        "dir INTEGER NOT NULL,ro INTEGER NOT NULL,stamp INTEGER NOT NULL,data BLOB NOT NULL);"
        "DELETE FROM files WHERE name IS NULL;"
        "INSERT OR IGNORE INTO files VALUES(1,'/',1,0,0,x'');");
    if (rc) {sqlite3_close(catalog);catalog=NULL;}
    return rc;
}
typedef int (*visit_t)(void *,const char *,int,int64_t,int,int,int64_t,int64_t);
int fx_catalog_scan(void *ctx,visit_t visit) {
    int rc=catalog_init();
    if (rc) return rc;
    sqlite3_stmt *s=NULL;
    rc=sqlite3_prepare_v2(catalog,"SELECT name,id,dir,ro,stamp,length(data) FROM files WHERE name IS NOT NULL",-1,&s,NULL);
    while (!rc) {
        rc=sqlite3_step(s);
        if (rc!=SQLITE_ROW) break;
        const unsigned char *p=sqlite3_column_text(s,0);
        rc=p?visit(ctx,(const char*)p,sqlite3_column_bytes(s,0),sqlite3_column_int64(s,1),
            sqlite3_column_int(s,2),sqlite3_column_int(s,3),sqlite3_column_int64(s,4),sqlite3_column_int64(s,5)):SQLITE_NOMEM;
    }
    sqlite3_finalize(s);
    return rc==SQLITE_DONE?0:rc;
}
// Operations 1..5 are metadata changes within one Rust-controlled transaction.
int fx_catalog_edit(int op,int64_t id,const char *path,int n,int flags,int64_t stamp) {
    if (op==6) return run_sql("BEGIN IMMEDIATE");
    if (op==7) return run_sql("COMMIT");
    if (op==8) return run_sql("ROLLBACK");
    const char *sql;
    switch(op){
    case 1: sql="INSERT INTO files(id,name,dir,ro,stamp,data) VALUES(?1,?2,?3,0,?4,x'')";break;
    case 2: sql="UPDATE files SET name=?2 WHERE id=?1";break;
    case 3: sql="UPDATE files SET name=NULL WHERE id=?1";break;
    case 4: sql="DELETE FROM files WHERE id=?1";break;
    case 5: sql="UPDATE files SET ro=?3,stamp=?4 WHERE id=?1";break;
    default:return SQLITE_MISUSE;
    }
    sqlite3_stmt *s=NULL;
    int rc=sqlite3_prepare_v2(catalog,sql,-1,&s,NULL);
    if (!rc) rc=sqlite3_bind_int64(s,1,id);
    if (!rc && (op==1||op==2)) rc=sqlite3_bind_text(s,2,path,n,SQLITE_STATIC);
    if (!rc && (op==1||op==5)) rc=sqlite3_bind_int(s,3,flags);
    if (!rc && (op==1||op==5)) rc=sqlite3_bind_int64(s,4,stamp);
    if (!rc) rc=sqlite3_step(s);
    sqlite3_finalize(s);
    return rc==SQLITE_DONE?(sqlite3_changes(catalog)==1?0:SQLITE_NOTFOUND):rc;
}
// op 0 read, 1 write, 2 resize. Caller bounds size and holds mutex.
int fx_catalog_io(int op,int64_t id,int size,int offset,void *data,int n,int64_t stamp) {
    int rc=0;
    if (op) {
        sqlite3_stmt *s=NULL;
        rc=sqlite3_prepare_v2(catalog,
            "UPDATE files SET stamp=?3,data=CASE WHEN length(data)=?2 THEN data "
            "WHEN length(data)>?2 THEN coalesce(substr(data,1,?2),x'') "
            "ELSE CAST(data||zeroblob(?2-length(data)) AS BLOB) END WHERE id=?1",-1,&s,NULL);
        if(!rc)rc=sqlite3_bind_int64(s,1,id);
        if(!rc)rc=sqlite3_bind_int(s,2,size);
        if(!rc)rc=sqlite3_bind_int64(s,3,stamp);
        if(!rc)rc=sqlite3_step(s);
        sqlite3_finalize(s);
        if(rc!=SQLITE_DONE)return rc;
        rc=0;
    }
    if(n){
        sqlite3_blob *b=NULL;
        rc=sqlite3_blob_open(catalog,"main","files","data",id,op!=0,&b);
        if(!rc)rc=op?sqlite3_blob_write(b,data,n,offset):sqlite3_blob_read(b,data,n,offset);
        int closed=sqlite3_blob_close(b);
        if(!rc)rc=closed;
    }
    return rc;
}
