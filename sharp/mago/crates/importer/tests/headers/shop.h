#include "price.h"

typedef struct shop_db Shop;
typedef struct { int width; const char *label; double ratio; } Box;
typedef enum { SHOP_OPEN = 1, SHOP_CLOSED = 2 } Mode;
union number { int whole; double real; };

Shop *shop_open(const char *name, Mode mode);
int shop_count(Shop *shop, const Box *boxes, unsigned long length);
void shop_close(Shop *shop);
int shop_log(Shop *shop, const char *format, ...);
Price shop_total(const Shop *shop);
