AC_PATH_PROG([RUSTUP], [rustup])
AS_VAR_IF([RUSTUP],, [AC_MSG_ERROR([ext/sharp builds with the Rust toolchain in the repository's rust-toolchain.toml. Install rustup.])])
PHP_SUBST([RUSTUP])

PHP_NEW_EXTENSION([sharp], [sharp.c sharp_table.c sharp_async.c sharp_pool.c], [no],, [-Werror=switch -DZEND_ENABLE_STATIC_TSRMLS_CACHE=1])
PHP_ADD_MAKEFILE_FRAGMENT

dnl The HTTP client, sharp/runtime/http, trusts the certificates the platform's store holds, which macOS keeps behind Security.
AS_CASE([$host_alias], [*darwin*], [PHP_ADD_FRAMEWORK([Security]) PHP_ADD_FRAMEWORK([CoreFoundation])])

dnl The Rust library links into libphp and each SAPI binary after ext/sharp's objects, as DTrace's objects do in
dnl build/php.m4. EXTRA_LIBS would put the build folder's path in php-config --libs, so a program that embeds libphp,
dnl as FrankenPHP does, would link it again and fail where the build folder is gone.
PHP_GLOBAL_OBJS="$PHP_GLOBAL_OBJS ext/sharp/target/release/libsharp.a"
