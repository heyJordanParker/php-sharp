/* What declares PHP's own classes and functions by name. A program that can ask for none of them by name has its own of
 * this function, which gives none, so it links none of them. */

extern const void *const sharp_every_built_in;

__attribute__((weak)) const void *sharp_built_ins(void)
{
	return &sharp_every_built_in;
}
