/* The functions of libcurl that sharp/runtime calls, for a program that names one of PHP's curl functions. It is an
 * archive of its own, so no other program links libcurl. The runtime's struct src/curl.rs `Curl` reads this table. */
#include <curl/curl.h>

static curl_version_info_data *version(void)
{
	return curl_version_info(CURLVERSION_NOW);
}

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
	void (*mime_data_from)(void);
	void (*mime_filename)(void);
	void (*mime_type)(void);
	void (*multi_init)(void);
	void (*multi_cleanup)(void);
	void (*multi_add)(void);
	void (*multi_remove)(void);
	void (*multi_perform)(void);
	void (*multi_wait)(void);
	void (*multi_info)(void);
	void (*multi_set)(void);
	void (*multi_error_text)(void);
	void (*push_header)(void);
	void (*share_init)(void);
	void (*share_cleanup)(void);
	void (*share_set)(void);
	void (*share_error_text)(void);
	void (*version)(void);
	void (*upkeep)(void);
	void (*pause)(void);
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
	FUNCTION(curl_mime_data_cb),
	FUNCTION(curl_mime_filename),
	FUNCTION(curl_mime_type),
	FUNCTION(curl_multi_init),
	FUNCTION(curl_multi_cleanup),
	FUNCTION(curl_multi_add_handle),
	FUNCTION(curl_multi_remove_handle),
	FUNCTION(curl_multi_perform),
	FUNCTION(curl_multi_wait),
	FUNCTION(curl_multi_info_read),
	FUNCTION((curl_multi_setopt)),
	FUNCTION(curl_multi_strerror),
	FUNCTION(curl_pushheader_bynum),
	FUNCTION(curl_share_init),
	FUNCTION(curl_share_cleanup),
	FUNCTION((curl_share_setopt)),
	FUNCTION(curl_share_strerror),
	FUNCTION(version),
	FUNCTION(curl_easy_upkeep),
	FUNCTION(curl_easy_pause),
};

const void *sharp_curl(void)
{
	return &table;
}
