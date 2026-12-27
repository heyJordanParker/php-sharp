/* What a program that links no ICU gets. intl/icu.c, in its own archive, takes this one's place. */
#include <stddef.h>

__attribute__((weak)) const void *sharp_icu(void)
{
	return NULL;
}
