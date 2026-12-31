/* The parts of the runtime a program can do without. The runtime reaches each through its function here. A program that
 * can't reach a part has its own of the function, which gives none, so it links none of the part. */

#define PART(gives, holds) \
	extern const void *const holds; \
	__attribute__((weak)) const void *gives(void) \
	{ \
		return &holds; \
	}

/* PHP's own classes and functions, by their names. */
PART(sharp_built_ins, sharp_every_built_in)
/* What code that knows an object by nothing but its class's name asks of it. */
PART(sharp_named_classes, sharp_every_named_class)
/* The encodings of text but UTF-8. */
PART(sharp_encodings, sharp_every_encoding)
/* What encrypts a Secret. */
PART(sharp_secrets, sharp_every_secret)
