/* The functions of SQLite that sharp/runtime calls, for a program that names PDO or SQLite3. It is an archive of its
 * own, so no other program links SQLite. The runtime's struct src/sqlite.rs `Sqlite` reads this table. */
#include <sqlite3.h>

static const struct {
	void (*libversion)(void);
	void (*open)(void);
	void (*close)(void);
	void (*errmsg)(void);
	void (*errcode)(void);
	void (*extended_errcode)(void);
	void (*busy_timeout)(void);
	void (*changes)(void);
	void (*last_insert_rowid)(void);
	void (*get_autocommit)(void);
	void (*prepare)(void);
	void (*step)(void);
	void (*reset)(void);
	void (*finalize)(void);
	void (*clear_bindings)(void);
	void (*stmt_readonly)(void);
	void (*bind_int64)(void);
	void (*bind_double)(void);
	void (*bind_text)(void);
	void (*bind_blob)(void);
	void (*bind_null)(void);
	void (*bind_parameter_count)(void);
	void (*bind_parameter_index)(void);
	void (*column_count)(void);
	void (*column_name)(void);
	void (*column_type)(void);
	void (*column_int64)(void);
	void (*column_double)(void);
	void (*column_blob)(void);
	void (*column_bytes)(void);
	void (*column_decltype)(void);
	void (*column_table_name)(void);
} table = {
#define FUNCTION(name) ((void (*)(void))(name))
	FUNCTION(sqlite3_libversion),
	FUNCTION(sqlite3_open_v2),
	FUNCTION(sqlite3_close_v2),
	FUNCTION(sqlite3_errmsg),
	FUNCTION(sqlite3_errcode),
	FUNCTION(sqlite3_extended_errcode),
	FUNCTION(sqlite3_busy_timeout),
	FUNCTION(sqlite3_changes),
	FUNCTION(sqlite3_last_insert_rowid),
	FUNCTION(sqlite3_get_autocommit),
	FUNCTION(sqlite3_prepare_v2),
	FUNCTION(sqlite3_step),
	FUNCTION(sqlite3_reset),
	FUNCTION(sqlite3_finalize),
	FUNCTION(sqlite3_clear_bindings),
	FUNCTION(sqlite3_stmt_readonly),
	FUNCTION(sqlite3_bind_int64),
	FUNCTION(sqlite3_bind_double),
	FUNCTION(sqlite3_bind_text),
	FUNCTION(sqlite3_bind_blob),
	FUNCTION(sqlite3_bind_null),
	FUNCTION(sqlite3_bind_parameter_count),
	FUNCTION(sqlite3_bind_parameter_index),
	FUNCTION(sqlite3_column_count),
	FUNCTION(sqlite3_column_name),
	FUNCTION(sqlite3_column_type),
	FUNCTION(sqlite3_column_int64),
	FUNCTION(sqlite3_column_double),
	FUNCTION(sqlite3_column_blob),
	FUNCTION(sqlite3_column_bytes),
	FUNCTION(sqlite3_column_decltype),
	FUNCTION(sqlite3_column_table_name),
};

const void *sharp_sqlite(void)
{
	return &table;
}
