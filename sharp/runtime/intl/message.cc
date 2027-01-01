/* `msgfmt_format_message` as ext/intl formats a message, over ICU's MessageFormat, which only C++ has. It uses nothing
 * of C++'s library, so a program links ICU's archives alone. src/library/intl.rs calls it through intl/icu.c's table. */
#include <unicode/messagepattern.h>
#include <unicode/msgfmt.h>
#include <unicode/timezone.h>
#include <unicode/ustring.h>

/* One argument by its name, with its value as each type a pattern can ask for. src/icu.rs `Argument` is this. */
struct Argument {
	const char *name;
	int32_t name_length;
	int64_t whole;
	double number;
	const char *text;
	int32_t text_length;
};

using icu::Formattable;
using icu::MessagePattern;
using icu::UnicodeString;

static UnicodeString decoded(const char *text, int32_t length)
{
	return UnicodeString::fromUTF8(icu::StringPiece(text, length));
}

/* What ext/intl converts an argument to, as its umsg_get_types reads the pattern: the pattern says, never the value. */
enum Type { ABSENT, STRING, DOUBLE, WHOLE, DATE };

static Type converted(const MessagePattern &pattern, int32_t at)
{
	switch (pattern.getPart(at).getArgType()) {
	case UMSGPAT_ARG_TYPE_NONE:
	case UMSGPAT_ARG_TYPE_SELECT:
		return STRING;
	case UMSGPAT_ARG_TYPE_SIMPLE: {
		UnicodeString type = pattern.getSubstring(pattern.getPart(at + 2));
		if (type == UnicodeString(u"date") || type == UnicodeString(u"time")) {
			return DATE;
		}
		const MessagePattern::Part &style = pattern.getPart(at + 3);
		bool integer = type == UnicodeString(u"number") && style.getType() == UMSGPAT_PART_TYPE_ARG_STYLE
			&& pattern.getSubstring(style) == UnicodeString(u"integer");
		return integer ? WHOLE : DOUBLE;
	}
	default:
		return DOUBLE;
	}
}

/* The one type the pattern gives the argument, or a mismatch where two of its places differ. */
static Type asked(const MessagePattern &pattern, const UnicodeString &name, UErrorCode *status)
{
	Type found = ABSENT;
	for (int32_t at = 0; at < pattern.countParts(); at++) {
		const MessagePattern::Part &part = pattern.getPart(at);
		if (part.getType() != UMSGPAT_PART_TYPE_ARG_START || pattern.getSubstring(pattern.getPart(at + 1)) != name) {
			continue;
		}
		Type type = converted(pattern, at);
		if (found != ABSENT && found != type) {
			*status = U_ARGUMENT_TYPE_MISMATCH;
		}
		found = type;
	}

	return found;
}

/* The length of the message in `out`, which can pass `capacity`, with ICU's status. */
extern "C" int32_t sharp_icu_format(const char *locale, const char *zone, const char *text, int32_t text_length,
	const Argument *given, int32_t count, char *out, int32_t capacity, UErrorCode *status)
{
	icu::TimeZone::adoptDefault(icu::TimeZone::createTimeZone(UnicodeString(zone, -1, US_INV)));
	UnicodeString source = decoded(text, text_length);
	UParseError where;
	icu::MessageFormat format(source, icu::Locale(locale), where, *status);
	MessagePattern pattern(source, &where, *status);
	if (U_FAILURE(*status)) {
		return 0;
	}
	UnicodeString *names = new UnicodeString[count + 1];
	Formattable *values = new Formattable[count + 1];
	for (int32_t at = 0; at < count; at++) {
		const Argument &argument = given[at];
		names[at] = decoded(argument.name, argument.name_length);
		switch (asked(pattern, names[at], status)) {
		case DATE:
			values[at] = Formattable(argument.number * 1000, Formattable::kIsDate);
			break;
		case DOUBLE:
			values[at] = Formattable(argument.number);
			break;
		case WHOLE:
			values[at] = Formattable(static_cast<int64_t>(argument.whole));
			break;
		default:
			values[at] = Formattable(decoded(argument.text, argument.text_length));
		}
	}
	UnicodeString written;
	format.format(names, values, count, written, *status);
	delete[] names;
	delete[] values;
	int32_t length = 0;
	if (U_SUCCESS(*status)) {
		u_strToUTF8(out, capacity, &length, written.getBuffer(), written.length(), status);
	}

	return length;
}
