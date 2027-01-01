/* What a program that links no libcurl gets. curl/curl.c, in its own archive, takes this one's place. */
#include <stddef.h>

__attribute__((weak)) const void *sharp_curl(void)
{
	return NULL;
}

__attribute__((weak)) const void *sharp_openssl(void)
{
	return NULL;
}
