/* What a program that links no SQLite gets. sqlite/sqlite.c, in its own archive, takes this one's place. */
#include <stddef.h>

__attribute__((weak)) const void *sharp_sqlite(void)
{
	return NULL;
}
