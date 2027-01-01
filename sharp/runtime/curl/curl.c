/* The functions of libcurl that sharp/runtime calls, for a program that names one of PHP's curl functions. It is an
 * archive of its own, so no other program links libcurl. The runtime's struct src/curl.rs `Curl` reads this table. */
#include <curl/curl.h>

static const struct {
	void (*global_init)(void);
	void (*init)(void);
	void (*cleanup)(void);
	void (*reset)(void);
	void (*duplicate)(void);
	void (*set)(void);
	void (*get)(void);
	void (*perform)(void);
	void (*error_text)(void);
	void (*escape)(void);
	void (*unescape)(void);
	void (*release)(void);
	void (*list_append)(void);
	void (*list_free)(void);
	void (*mime_new)(void);
	void (*mime_part)(void);
	void (*mime_name)(void);
	void (*mime_data)(void);
	void (*mime_free)(void);
	void (*version_info)(void);
} table = {
#define FUNCTION(name) ((void (*)(void))(name))
	FUNCTION(curl_global_init),
	FUNCTION(curl_easy_init),
	FUNCTION(curl_easy_cleanup),
	FUNCTION(curl_easy_reset),
	FUNCTION(curl_easy_duphandle),
	FUNCTION((curl_easy_setopt)),
	FUNCTION((curl_easy_getinfo)),
	FUNCTION(curl_easy_perform),
	FUNCTION(curl_easy_strerror),
	FUNCTION(curl_easy_escape),
	FUNCTION(curl_easy_unescape),
	FUNCTION(curl_free),
	FUNCTION(curl_slist_append),
	FUNCTION(curl_slist_free_all),
	FUNCTION(curl_mime_init),
	FUNCTION(curl_mime_addpart),
	FUNCTION(curl_mime_name),
	FUNCTION(curl_mime_data),
	FUNCTION(curl_mime_free),
	FUNCTION(curl_version_info),
};

const void *sharp_curl(void)
{
	return &table;
}
