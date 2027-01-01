/* What ext/date/php_date.c asks of timelib, for src/date.rs. */

#include <string.h>

#include "timelib.h"
#include "timelib_private.h"

typedef struct zone_held {
	char *name;
	timelib_tzinfo *zone;
	struct zone_held *next;
} zone_held;

/* php_date.c's tzcache: each zone a thread reads is read once. */
static __thread zone_held *zones;

static timelib_tzinfo *zone_read(const char *name, const timelib_tzdb *database, int *error)
{
	zone_held *held;

	for (held = zones; held; held = held->next) {
		if (strcmp(held->name, name) == 0) {
			return held->zone;
		}
	}

	timelib_tzinfo *zone = timelib_parse_tzfile(name, database, error);
	if (zone) {
		held = malloc(sizeof(zone_held));
		held->name = strdup(name);
		held->zone = zone;
		held->next = zones;
		zones = held;
	}

	return zone;
}

int sharp_date_zone_valid(const char *name)
{
	return timelib_timezone_id_is_valid(name, timelib_builtin_db());
}

timelib_tzinfo *sharp_date_zone(const char *name)
{
	int error;

	return zone_read(name, timelib_builtin_db(), &error);
}

/* The offset from UTC, whether summer time is on, and the abbreviation a zone has at a time. */
void sharp_date_offset(timelib_tzinfo *zone, long long timestamp, long long *offset, int *dst, char abbreviation[16])
{
	timelib_time_offset *found = timelib_get_time_zone_info(timestamp, zone);

	*offset = found->offset;
	*dst = found->is_dst;
	strncpy(abbreviation, found->abbr, 15);
	abbreviation[15] = 0;
	timelib_time_offset_dtor(found);
}

static timelib_time *local(timelib_tzinfo *zone, long long now)
{
	timelib_time *time = timelib_time_ctor();

	if (zone) {
		time->tz_info = zone;
		time->zone_type = TIMELIB_ZONETYPE_ID;
		timelib_unixtime2local(time, now);
	} else {
		timelib_unixtime2gmt(time, now);
	}

	return time;
}

/* strtotime: 1 with the time, 0 where the text is no time, -1 where it doesn't fit. */
int sharp_date_strtotime(const char *text, size_t length, long long now_at, timelib_tzinfo *zone, long long *out)
{
	timelib_error_container *errors;
	timelib_time *now = local(zone, now_at);
	timelib_time *time = timelib_strtotime(text, length, &errors, timelib_builtin_db(), zone_read);
	int failed = errors->error_count;
	int too_far = 0;

	timelib_error_container_dtor(errors);
	if (!failed) {
		timelib_fill_holes(time, now, TIMELIB_NO_CLONE);
		timelib_update_ts(time, zone);
		*out = timelib_date_to_int(time, &too_far);
	}
	timelib_time_dtor(now);
	timelib_time_dtor(time);

	return failed ? 0 : too_far ? -1 : 1;
}

/* What sharp_date_parse tells of a text, in the order php_date_do_return_parsed_time writes it. A field with no name is
 * keyed by its number. */
enum { PARSED_BOOL, PARSED_INT, PARSED_FLOAT, PARSED_TEXT, PARSED_OPEN, PARSED_CLOSE };

typedef void (*parsed_field)(void *into, const char *name, int kind, long long number, double real, const char *text);

static void parsed_int(parsed_field field, void *into, const char *name, long long number)
{
	field(into, name, PARSED_INT, number, 0, NULL);
}

static void parsed_bool(parsed_field field, void *into, const char *name, int truth)
{
	field(into, name, PARSED_BOOL, truth, 0, NULL);
}

static void parsed_text(parsed_field field, void *into, const char *name, const char *text)
{
	field(into, name, PARSED_TEXT, 0, 0, text);
}

static void parsed_set(parsed_field field, void *into, const char *name, long long number)
{
	if (number == TIMELIB_UNSET) {
		parsed_bool(field, into, name, 0);
	} else {
		parsed_int(field, into, name, number);
	}
}

static void parsed_messages(parsed_field field, void *into, const char *count_name, const char *name, int count,
	const timelib_error_message *messages)
{
	parsed_int(field, into, count_name, count);
	field(into, name, PARSED_OPEN, 0, 0, NULL);
	for (int i = 0; i < count; i++) {
		field(into, NULL, PARSED_TEXT, messages[i].position, 0, messages[i].message);
	}
	field(into, NULL, PARSED_CLOSE, 0, 0, NULL);
}

/* date_parse, or date_parse_from_format where there is a format. */
void sharp_date_parse(const char *format, const char *text, size_t length, void *into, parsed_field field)
{
	timelib_error_container *errors;
	timelib_time *time = format
		? timelib_parse_from_format(format, text, length, &errors, timelib_builtin_db(), zone_read)
		: timelib_strtotime(text, length, &errors, timelib_builtin_db(), zone_read);

	parsed_set(field, into, "year", time->y);
	parsed_set(field, into, "month", time->m);
	parsed_set(field, into, "day", time->d);
	parsed_set(field, into, "hour", time->h);
	parsed_set(field, into, "minute", time->i);
	parsed_set(field, into, "second", time->s);
	if (time->us == TIMELIB_UNSET) {
		parsed_bool(field, into, "fraction", 0);
	} else {
		field(into, "fraction", PARSED_FLOAT, 0, (double)time->us / 1000000.0, NULL);
	}
	parsed_messages(field, into, "warning_count", "warnings", errors->warning_count, errors->warning_messages);
	parsed_messages(field, into, "error_count", "errors", errors->error_count, errors->error_messages);
	timelib_error_container_dtor(errors);

	parsed_bool(field, into, "is_localtime", time->is_localtime);
	if (time->is_localtime) {
		parsed_set(field, into, "zone_type", time->zone_type);
		switch (time->zone_type) {
			case TIMELIB_ZONETYPE_OFFSET:
				parsed_set(field, into, "zone", time->z);
				parsed_bool(field, into, "is_dst", time->dst);
				break;
			case TIMELIB_ZONETYPE_ID:
				if (time->tz_abbr) {
					parsed_text(field, into, "tz_abbr", time->tz_abbr);
				}
				if (time->tz_info) {
					parsed_text(field, into, "tz_id", time->tz_info->name);
				}
				break;
			case TIMELIB_ZONETYPE_ABBR:
				parsed_set(field, into, "zone", time->z);
				parsed_bool(field, into, "is_dst", time->dst);
				parsed_text(field, into, "tz_abbr", time->tz_abbr);
				break;
		}
	}
	if (time->have_relative) {
		field(into, "relative", PARSED_OPEN, 0, 0, NULL);
		parsed_int(field, into, "year", time->relative.y);
		parsed_int(field, into, "month", time->relative.m);
		parsed_int(field, into, "day", time->relative.d);
		parsed_int(field, into, "hour", time->relative.h);
		parsed_int(field, into, "minute", time->relative.i);
		parsed_int(field, into, "second", time->relative.s);
		if (time->relative.have_weekday_relative) {
			parsed_int(field, into, "weekday", time->relative.weekday);
		}
		if (time->relative.have_special_relative && (time->relative.special.type == TIMELIB_SPECIAL_WEEKDAY)) {
			parsed_int(field, into, "weekdays", time->relative.special.amount);
		}
		if (time->relative.first_last_day_of) {
			parsed_bool(field, into, time->relative.first_last_day_of == TIMELIB_SPECIAL_FIRST_DAY_OF_MONTH
				? "first_day_of_month" : "last_day_of_month", 1);
		}
		field(into, NULL, PARSED_CLOSE, 0, 0, NULL);
	}
	timelib_time_dtor(time);
}

/* php_mktime, over hour, minute, second, month, day and year, each given or not. No zone is UTC. */
int sharp_date_mktime(timelib_tzinfo *zone, long long now_at, const long long *fields, unsigned given, long long *out)
{
	timelib_time *now = local(zone, now_at);
	int too_far = 0;

	if (given & 1) now->h = fields[0];
	if (given & 2) now->i = fields[1];
	if (given & 4) now->s = fields[2];
	if (given & 8) now->m = fields[3];
	if (given & 16) now->d = fields[4];
	if (given & 32) {
		long long year = fields[5];

		if (year >= 0 && year < 70) {
			year += 2000;
		} else if (year >= 70 && year <= 100) {
			year += 1900;
		}
		now->y = year;
	}
	timelib_update_ts(now, zone);
	*out = timelib_date_to_int(now, &too_far);
	timelib_time_dtor(now);

	return !too_far;
}

/* php_date.c's DateTime and DateTimeZone, whose objects each hold a timelib_time. A zone's holds its zone alone. */

static void parse_message(char message[256], const char *text, size_t length,
	const timelib_error_container *errors)
{
	const timelib_error_message *first = &errors->error_messages[0];

	snprintf(message, 256, "Failed to parse time string (%.*s) at position %d (%c): %s", (int) length, text,
		first->position,
		first->character ? first->character : ' ', first->message);
}

/* The last parse's warnings and errors, where it had any, which getLastErrors answers. */
static __thread timelib_error_container *last_errors;

static void keep_errors(timelib_error_container *errors)
{
	if (last_errors) {
		timelib_error_container_dtor(last_errors);
		last_errors = NULL;
	}
	if (errors && (errors->warning_count || errors->error_count)) {
		last_errors = errors;
	} else if (errors) {
		timelib_error_container_dtor(errors);
	}
}

/* How many warnings, or errors, the last parse had, or -1 where it had neither. */
int sharp_date_last_count(int warnings)
{
	if (!last_errors) {
		return -1;
	}

	return warnings ? last_errors->warning_count : last_errors->error_count;
}

int sharp_date_last_at(int warnings, int at, const char **message)
{
	const timelib_error_message *said = warnings ? &last_errors->warning_messages[at] : &last_errors->error_messages[at];

	*message = said->message;

	return said->position;
}

/* timezone_initialize: the zone the name says, or NULL where it says none. */
timelib_time *sharp_date_zone_new(const char *name)
{
	const char *tz = name;
	int dst, not_found;
	timelib_time *zone = timelib_time_ctor();

	zone->z = timelib_parse_zone(&tz, &dst, zone, &not_found, timelib_builtin_db(), zone_read);
	zone->dst = dst;
	if (zone->z >= 100 * 60 * 60 || zone->z <= -100 * 60 * 60 || not_found || *tz != '\0') {
		timelib_time_dtor(zone);
		return NULL;
	}

	return zone;
}

/* What a DateTimeZone of a name is: 1 for a zone of the database, with its rules and whether its getTransitions lists a
 * change, 0 for an offset or an abbreviation, with its offset, and -1 where the name says no zone. */
int sharp_date_zone_read(const char *name, timelib_tzinfo **rules, long long *offset, int *changes)
{
	timelib_time *zone = sharp_date_zone_new(name);
	int found;

	if (!zone) {
		return -1;
	}
	found = zone->zone_type == TIMELIB_ZONETYPE_ID;
	if (found) {
		*rules = zone->tz_info;
		*changes = zone->tz_info->bit64.timecnt > 0;
	} else {
		/* Only an abbreviation says whether it is summer time. */
		*offset = zone->z + (zone->zone_type == TIMELIB_ZONETYPE_ABBR ? zone->dst * 3600 : 0);
	}
	timelib_time_dtor(zone);

	return found;
}

/* The offset from UTC a zone of the database has at a time, and since when, or INT64_MIN where timelib tells no time. */
long long sharp_date_zone_offset(timelib_tzinfo *rules, long long timestamp, long long *since)
{
	timelib_sll changed = INT64_MIN;
	unsigned int dst;
	int32_t offset = 0;

	timelib_get_time_zone_offset_info(timestamp, rules, &offset, &changed, &dst);
	*since = changed;

	return offset;
}

/* php_date_initialize: the time the text says in the zone given, or else its own, or else the default one, read by
 * the format where there is one. NULL with the message where the text is no time. */
timelib_time *sharp_date_new(const char *text, size_t length, const char *format, long long sec, long long usec,
	const timelib_time *given, timelib_tzinfo *fallback, char message[256])
{
	timelib_time *time;
	timelib_error_container *errors = NULL;
	timelib_tzinfo *tzi = NULL;
	int is_now;

	if (format) {
		time = timelib_parse_from_format(format, text, length, &errors, timelib_builtin_db(), zone_read);
	} else {
		if (length == 0) {
			text = "now";
			length = 3;
		}
		time = timelib_strtotime(text, length, &errors, timelib_builtin_db(), zone_read);
	}
	if (errors && errors->error_count) {
		parse_message(message, text, length, errors);
		keep_errors(errors);
		timelib_time_dtor(time);
		return NULL;
	}
	keep_errors(errors);

	timelib_time *now = timelib_time_ctor();
	now->zone_type = TIMELIB_ZONETYPE_ID;
	if (given) {
		now->zone_type = given->zone_type;
		tzi = given->tz_info;
		now->z = given->z;
		now->dst = given->dst;
		now->tz_abbr = given->tz_abbr ? timelib_strdup(given->tz_abbr) : NULL;
	} else {
		tzi = time->tz_info ? time->tz_info : fallback;
	}
	if (now->zone_type == TIMELIB_ZONETYPE_ID) {
		now->tz_info = tzi;
	}
	timelib_unixtime2local(now, sec);
	now->us = usec;

	is_now = !format && length == 3 && memcmp(text, "now", 3) == 0;
	if (is_now) {
		timelib_time_dtor(time);
		return now;
	}
	timelib_fill_holes(time, now, format ? TIMELIB_NO_CLONE | TIMELIB_OVERRIDE_TIME : TIMELIB_NO_CLONE);
	timelib_update_ts(time, tzi);
	timelib_update_from_sse(time);
	time->have_relative = 0;
	timelib_time_dtor(now);

	return time;
}

/* php_date_modify: 0 with the message where the text is no time. */
int sharp_date_modify(timelib_time *time, const char *text, size_t length, char message[256])
{
	timelib_error_container *errors = NULL;
	timelib_time *said = timelib_strtotime(text, length, &errors, timelib_builtin_db(), zone_read);

	if (errors && errors->error_count) {
		parse_message(message, text, length, errors);
		keep_errors(errors);
		timelib_time_dtor(said);
		return 0;
	}
	keep_errors(errors);

	memcpy(&time->relative, &said->relative, sizeof(timelib_rel_time));
	time->have_relative = said->have_relative;
	time->sse_uptodate = 0;
	if (said->y != TIMELIB_UNSET) {
		time->y = said->y;
	}
	if (said->m != TIMELIB_UNSET) {
		time->m = said->m;
	}
	if (said->d != TIMELIB_UNSET) {
		time->d = said->d;
	}
	if (said->h != TIMELIB_UNSET) {
		time->h = said->h;
		time->i = said->i != TIMELIB_UNSET ? said->i : 0;
		time->s = said->i != TIMELIB_UNSET && said->s != TIMELIB_UNSET ? said->s : 0;
	}
	if (said->us != TIMELIB_UNSET) {
		time->us = said->us;
	}
	/* `@<timestamp>` sets the zone to UTC. */
	if (said->y == 1970 && said->m == 1 && said->d == 1 && said->h == 0 && said->i == 0 && said->s == 0 &&
		said->us == 0 && said->have_zone && said->zone_type == TIMELIB_ZONETYPE_OFFSET && said->z == 0 &&
		said->dst == 0) {
		timelib_set_timezone_from_offset(time, 0);
	}
	timelib_time_dtor(said);

	timelib_update_ts(time, NULL);
	timelib_update_from_sse(time);
	time->have_relative = 0;
	memset(&time->relative, 0, sizeof(time->relative));

	return 1;
}

void sharp_date_set_date(timelib_time *time, long long year, long long month, long long day)
{
	time->y = year;
	time->m = month;
	time->d = day;
	timelib_update_ts(time, NULL);
}

void sharp_date_set_time(timelib_time *time, long long hour, long long minute, long long second, long long usec)
{
	time->h = hour;
	time->i = minute;
	time->s = second;
	time->us = usec;
	timelib_update_ts(time, NULL);
	timelib_update_from_sse(time);
}

void sharp_date_set_microsecond(timelib_time *time, long long usec)
{
	time->us = usec;
	timelib_update_ts(time, NULL);
}

void sharp_date_set_timestamp(timelib_time *time, long long timestamp)
{
	timelib_unixtime2local(time, timestamp);
	timelib_update_ts(time, NULL);
	time->us = 0;
}

void sharp_date_set_zone(timelib_time *time, const timelib_time *zone)
{
	if (zone->zone_type == TIMELIB_ZONETYPE_OFFSET) {
		timelib_set_timezone_from_offset(time, zone->z);
	} else if (zone->zone_type == TIMELIB_ZONETYPE_ABBR) {
		timelib_abbr_info info = {zone->z, zone->tz_abbr, zone->dst};

		timelib_set_timezone_from_abbr(time, info);
	} else {
		timelib_set_timezone(time, zone->tz_info);
	}
	timelib_unixtime2local(time, time->sse);
}

/* The zone a time is in, alone. */
timelib_time *sharp_date_zone_of(const timelib_time *time)
{
	timelib_time *zone = timelib_time_ctor();

	zone->zone_type = time->zone_type;
	zone->tz_info = time->tz_info;
	zone->z = time->z;
	zone->dst = time->dst;
	zone->tz_abbr = time->tz_abbr ? timelib_strdup(time->tz_abbr) : NULL;

	return zone;
}

timelib_time *sharp_date_clone(const timelib_time *time)
{
	return timelib_time_clone((timelib_time *) time);
}

void sharp_date_free(timelib_time *time)
{
	timelib_time_dtor(time);
}

/* The time's instant, and its zone's offset, summer time, kind, abbreviation and name there. */
void sharp_date_read(const timelib_time *time, long long *sse, long long *usec, long long *offset, int *dst, int *kind,
	const char **abbreviation, const char **name, char buffer[16])
{
	*sse = time->sse;
	*usec = time->us;
	*kind = time->zone_type;
	*offset = 0;
	*dst = 0;
	*abbreviation = "";
	*name = "";
	if (time->zone_type == TIMELIB_ZONETYPE_ID && time->tz_info) {
		timelib_time_offset *found = timelib_get_time_zone_info(time->sse, time->tz_info);

		*offset = found->offset;
		*dst = found->is_dst;
		strncpy(buffer, found->abbr, 15);
		buffer[15] = 0;
		*abbreviation = buffer;
		*name = time->tz_info->name;
		timelib_time_offset_dtor(found);
	} else if (time->zone_type == TIMELIB_ZONETYPE_OFFSET) {
		*offset = time->z;
	} else if (time->zone_type == TIMELIB_ZONETYPE_ABBR) {
		*offset = time->z + time->dst * 3600;
		*dst = time->dst;
		*abbreviation = time->tz_abbr;
		*name = time->tz_abbr;
	}
}

/* date_interval_initialize: the interval an ISO 8601 text says, or NULL with the message. */
timelib_rel_time *sharp_interval_new(const char *text, size_t length, char message[256])
{
	timelib_time *begin = NULL, *end = NULL;
	timelib_rel_time *period = NULL;
	timelib_error_container *errors = NULL;
	int recurrences = 0;

	timelib_strtointerval(text, length, &begin, &end, &period, &recurrences, &errors);
	if (errors->error_count > 0) {
		snprintf(message, 256, "Unknown or bad format (%.*s)", (int) length, text);
		if (period) {
			timelib_rel_time_dtor(period);
			period = NULL;
		}
	} else if (!period) {
		if (begin && end) {
			timelib_update_ts(begin, NULL);
			timelib_update_ts(end, NULL);
			period = timelib_diff(begin, end);
		} else {
			snprintf(message, 256, "Failed to parse interval (%.*s)", (int) length, text);
		}
	}
	timelib_error_container_dtor(errors);
	timelib_free(begin);
	timelib_free(end);

	return period;
}

/* date_interval_instantiate_from_time: the interval a relative text says, or NULL with the message. */
timelib_rel_time *sharp_interval_said(const char *text, size_t length, char message[256])
{
	timelib_error_container *errors = NULL;
	timelib_time *time = timelib_strtotime(text, length, &errors, timelib_builtin_db(), zone_read);
	timelib_rel_time *said = NULL;

	if (errors->error_count > 0) {
		const timelib_error_message *first = &errors->error_messages[0];

		snprintf(message, 256, "Unknown or bad format (%.*s) at position %d (%c): %s", (int) length, text,
			first->position, first->character ? first->character : ' ', first->message);
	} else if (time->have_date || time->have_time || time->have_zone) {
		snprintf(message, 256, "String '%.*s' contains non-relative elements", (int) length, text);
	} else {
		said = timelib_rel_time_clone(&time->relative);
	}
	timelib_error_container_dtor(errors);
	timelib_time_dtor(time);

	return said;
}

timelib_rel_time *sharp_date_diff(timelib_time *from, timelib_time *to)
{
	return timelib_diff(from, to);
}

/* php_date_add and php_date_sub: 0 where a subtraction can't take the interval. */
int sharp_date_move(timelib_time **time, timelib_rel_time *interval, int civil, int back)
{
	timelib_time *moved;

	if (back && (interval->have_weekday_relative || interval->have_special_relative)) {
		return 0;
	}
	if (back) {
		moved = civil ? timelib_sub(*time, interval) : timelib_sub_wall(*time, interval);
	} else {
		moved = civil ? timelib_add(*time, interval) : timelib_add_wall(*time, interval);
	}
	timelib_time_dtor(*time);
	*time = moved;

	return 1;
}

static timelib_sll *interval_part(timelib_rel_time *interval, int part)
{
	timelib_sll *parts[] = {&interval->y, &interval->m, &interval->d, &interval->h, &interval->i, &interval->s,
		&interval->us, NULL, &interval->days};

	return parts[part];
}

/* The part by its place in y, m, d, h, i, s, us, invert, days. */
long long sharp_interval_part(timelib_rel_time *interval, int part)
{
	return part == 7 ? interval->invert : *interval_part(interval, part);
}

void sharp_interval_set(timelib_rel_time *interval, int part, long long value)
{
	if (part == 7) {
		interval->invert = value != 0;
	} else {
		*interval_part(interval, part) = value;
	}
}

void sharp_interval_free(timelib_rel_time *interval)
{
	timelib_rel_time_dtor(interval);
}

timelib_rel_time *sharp_interval_clone(timelib_rel_time *interval)
{
	return timelib_rel_time_clone(interval);
}
