/* The functions of OpenSSL that sharp/runtime calls, for a program that names one of PHP's openssl functions. It is
 * archived beside libcurl's table, whose libraries hold OpenSSL. The runtime's struct src/openssl.rs `Openssl` reads
 * this table. Each function does what ext/openssl does. */
#include <openssl/bn.h>
#include <openssl/pem.h>
#include <openssl/x509v3.h>

/* An encrypted PEM has no password to ask anyone for, so the empty one is given. */
static void *read_certificate(const void *data, int length, int der)
{
	BIO *in = BIO_new_mem_buf(data, length);
	if (in == NULL) {
		return NULL;
	}
	X509 *certificate = PEM_read_bio_X509(in, NULL, NULL, "");
	if (certificate == NULL && der && BIO_reset(in) == 1) {
		certificate = d2i_X509_bio(in, NULL);
	}
	BIO_free(in);
	return certificate;
}

static void free_certificate(void *certificate)
{
	X509_free(certificate);
}

static void release(void *held)
{
	OPENSSL_free(held);
}

static const X509_NAME *name_of(const void *certificate, int issuer)
{
	return issuer ? X509_get_issuer_name(certificate) : X509_get_subject_name(certificate);
}

static char *one_line(const void *certificate, int issuer)
{
	return X509_NAME_oneline(name_of(certificate, issuer), NULL, 0);
}

static int entry_count(const void *certificate, int issuer)
{
	return X509_NAME_entry_count(name_of(certificate, issuer));
}

/* The entry's name, and its value in memory the caller releases. It gives the value's length, or -1. */
static int entry(const void *certificate, int issuer, int at, int short_name, const char **key, unsigned char **value)
{
	const X509_NAME_ENTRY *held = X509_NAME_get_entry(name_of(certificate, issuer), at);
	int nid = OBJ_obj2nid(X509_NAME_ENTRY_get_object(held));
	const ASN1_STRING *text = X509_NAME_ENTRY_get_data(held);

	*key = short_name ? OBJ_nid2sn(nid) : OBJ_nid2ln(nid);
	if (ASN1_STRING_type(text) != V_ASN1_UTF8STRING) {
		return ASN1_STRING_to_UTF8(value, text);
	}
	int length = ASN1_STRING_length(text);
	*value = OPENSSL_memdup(ASN1_STRING_get0_data(text), length ? length : 1);
	return *value == NULL ? -1 : length;
}

static unsigned long subject_hash(void *certificate)
{
	return X509_subject_name_hash(certificate);
}

static long version(const void *certificate)
{
	return X509_get_version(certificate);
}

static char *serial(void *certificate, int hex)
{
	ASN1_INTEGER *number = X509_get_serialNumber(certificate);
	if (!hex) {
		return i2s_ASN1_INTEGER(NULL, number);
	}
	BIGNUM *big = ASN1_INTEGER_to_BN(number, NULL);
	if (big == NULL) {
		return NULL;
	}
	char *written = BN_bn2hex(big);
	BN_free(big);
	return written;
}

/* The time a certificate holds from, or to. It gives whether its year has four digits, or -1 for another type. */
static int validity(const void *certificate, int to, const unsigned char **data, int *length)
{
	const ASN1_TIME *time = to ? X509_get0_notAfter(certificate) : X509_get0_notBefore(certificate);
	int type = ASN1_STRING_type(time);

	*data = ASN1_STRING_get0_data(time);
	*length = ASN1_STRING_length(time);
	return type == V_ASN1_UTCTIME ? 0 : type == V_ASN1_GENERALIZEDTIME ? 1 : -1;
}

static const unsigned char *alias(void *certificate, int *length)
{
	return X509_alias_get0(certificate, length);
}

static int signature(const void *certificate, const char **short_name, const char **long_name)
{
	int nid = X509_get_signature_nid(certificate);
	*short_name = OBJ_nid2sn(nid);
	*long_name = OBJ_nid2ln(nid);
	return nid;
}

static int purpose_count(void)
{
	return X509_PURPOSE_get_count();
}

/* Whether the certificate serves the purpose, as itself and as an authority. It gives the purpose's number. */
static int purpose(void *certificate, int at, int short_name, const char **name, int *serves)
{
	const X509_PURPOSE *held = X509_PURPOSE_get0(at);
	int id = X509_PURPOSE_get_id(held);

	serves[0] = X509_check_purpose(certificate, id, 0);
	serves[1] = X509_check_purpose(certificate, id, 1);
	*name = short_name ? X509_PURPOSE_get0_sname(held) : X509_PURPOSE_get0_name(held);
	return id;
}

static int extension_count(const void *certificate)
{
	return X509_get_ext_count(certificate);
}

/* CVE-2013-4073: each name is written whole, past any NUL in it. */
static int subject_alt_name(BIO *bio, X509_EXTENSION *extension)
{
	const X509V3_EXT_METHOD *method = X509V3_EXT_get(extension);
	if (method == NULL) {
		return 0;
	}
	const ASN1_OCTET_STRING *data = X509_EXTENSION_get_data(extension);
	const unsigned char *at = ASN1_STRING_get0_data(data);
	long length = ASN1_STRING_length(data);
	GENERAL_NAMES *names = method->it
		? (GENERAL_NAMES *) ASN1_item_d2i(NULL, &at, length, ASN1_ITEM_ptr(method->it))
		: (GENERAL_NAMES *) method->d2i(NULL, &at, length);
	if (names == NULL) {
		return 0;
	}
	int count = sk_GENERAL_NAME_num(names);
	for (int i = 0; i < count; i++) {
		GENERAL_NAME *name = sk_GENERAL_NAME_value(names, i);
		const char *kind = name->type == GEN_EMAIL ? "email:"
			: name->type == GEN_DNS ? "DNS:"
			: name->type == GEN_URI ? "URI:" : NULL;
		if (kind != NULL) {
			BIO_puts(bio, kind);
			BIO_write(bio, ASN1_STRING_get0_data(name->d.ia5), ASN1_STRING_length(name->d.ia5));
		} else {
			GENERAL_NAME_print(bio, name);
		}
		if (i < count - 1) {
			BIO_puts(bio, ", ");
		}
	}
	sk_GENERAL_NAME_pop_free(names, GENERAL_NAME_free);
	return 1;
}

/* The extension's name, written into `numbered` where it has none, and its text in memory the caller releases. It
 * gives 0 for a subjectAltName that does not read. */
static int extension(const void *certificate, int at, char *numbered, int room, const char **name, char **text,
	long *length)
{
	X509_EXTENSION *held = X509_get_ext(certificate, at);
	int nid = OBJ_obj2nid(X509_EXTENSION_get_object(held));

	if (nid != NID_undef) {
		*name = OBJ_nid2sn(nid);
	} else {
		OBJ_obj2txt(numbered, room, X509_EXTENSION_get_object(held), 1);
		*name = numbered;
	}
	BIO *bio = BIO_new(BIO_s_mem());
	if (bio == NULL) {
		return 0;
	}
	const void *found = NULL;
	if (nid == NID_subject_alt_name) {
		if (!subject_alt_name(bio, held)) {
			BIO_free(bio);
			return 0;
		}
		*length = BIO_get_mem_data(bio, &found);
	} else if (X509V3_EXT_print(bio, held, 0, 0) > 0) {
		*length = BIO_get_mem_data(bio, &found);
	} else {
		const ASN1_OCTET_STRING *data = X509_EXTENSION_get_data(held);
		found = ASN1_STRING_get0_data(data);
		*length = ASN1_STRING_length(data);
	}
	*text = OPENSSL_memdup(found, *length ? *length : 1);
	BIO_free(bio);
	return *text != NULL;
}

static const struct {
	void (*read)(void);
	void (*free_certificate)(void);
	void (*release)(void);
	void (*one_line)(void);
	void (*entry_count)(void);
	void (*entry)(void);
	void (*subject_hash)(void);
	void (*version)(void);
	void (*serial)(void);
	void (*validity)(void);
	void (*alias)(void);
	void (*signature)(void);
	void (*purpose_count)(void);
	void (*purpose)(void);
	void (*extension_count)(void);
	void (*extension)(void);
} table = {
#define FUNCTION(name) ((void (*)(void))(name))
	FUNCTION(read_certificate),
	FUNCTION(free_certificate),
	FUNCTION(release),
	FUNCTION(one_line),
	FUNCTION(entry_count),
	FUNCTION(entry),
	FUNCTION(subject_hash),
	FUNCTION(version),
	FUNCTION(serial),
	FUNCTION(validity),
	FUNCTION(alias),
	FUNCTION(signature),
	FUNCTION(purpose_count),
	FUNCTION(purpose),
	FUNCTION(extension_count),
	FUNCTION(extension),
};

const void *sharp_openssl(void)
{
	return &table;
}
