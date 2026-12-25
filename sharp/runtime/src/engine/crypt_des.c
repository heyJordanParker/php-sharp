#include <string.h>

#include "crypt_freesec.h"

/* PHP's DES `crypt`, whose tables are filled once before any call, into `out`: whether the salt is one it takes. */
void sharp_des_init(void) {
    _crypt_extended_init();
}

int sharp_des_crypt(const char *password, const char *salt, char *out, size_t length) {
    struct php_crypt_extended_data data;

    memset(&data, 0, sizeof(data));
    const char *hash = _crypt_extended_r((const unsigned char *) password, salt, &data);
    if (!hash || strlen(hash) >= length) {
        return 0;
    }
    strcpy(out, hash);

    return 1;
}
