//! The calls of Z3's C API the law checker makes.

#![allow(non_snake_case, unsafe_code)]

use std::ffi::c_char;
use std::ffi::c_int;
use std::ffi::c_uint;
use std::ffi::c_void;

/// Every handle of Z3 is a pointer it owns until its context is deleted.
pub(crate) type Ptr = *mut c_void;

pub(crate) const UNSAT: c_int = -1;
pub(crate) const SAT: c_int = 1;

unsafe extern "C" {
    pub(crate) fn Z3_mk_config() -> Ptr;
    pub(crate) fn Z3_set_param_value(config: Ptr, name: *const c_char, value: *const c_char);
    pub(crate) fn Z3_del_config(config: Ptr);
    pub(crate) fn Z3_mk_context(config: Ptr) -> Ptr;
    pub(crate) fn Z3_del_context(c: Ptr);
    pub(crate) fn Z3_set_error_handler(c: Ptr, handler: Option<extern "C" fn(Ptr, c_int)>);
    pub(crate) fn Z3_get_error_code(c: Ptr) -> c_int;
    pub(crate) fn Z3_get_error_msg(c: Ptr, code: c_int) -> *const c_char;
    pub(crate) fn Z3_mk_string_symbol(c: Ptr, name: *const c_char) -> Ptr;

    pub(crate) fn Z3_mk_bool_sort(c: Ptr) -> Ptr;
    pub(crate) fn Z3_mk_int_sort(c: Ptr) -> Ptr;
    pub(crate) fn Z3_mk_string_sort(c: Ptr) -> Ptr;
    pub(crate) fn Z3_mk_array_sort(c: Ptr, domain: Ptr, range: Ptr) -> Ptr;
    pub(crate) fn Z3_get_array_sort_domain(c: Ptr, sort: Ptr) -> Ptr;
    pub(crate) fn Z3_get_domain(c: Ptr, function: Ptr, at: c_uint) -> Ptr;
    pub(crate) fn Z3_get_range(c: Ptr, function: Ptr) -> Ptr;
    pub(crate) fn Z3_get_domain_size(c: Ptr, function: Ptr) -> c_uint;
    pub(crate) fn Z3_get_array_sort_range(c: Ptr, sort: Ptr) -> Ptr;
    pub(crate) fn Z3_mk_tuple_sort(
        c: Ptr,
        name: Ptr,
        count: c_uint,
        names: *const Ptr,
        sorts: *const Ptr,
        make: *mut Ptr,
        projections: *mut Ptr,
    ) -> Ptr;
    pub(crate) fn Z3_mk_select(c: Ptr, array: Ptr, at: Ptr) -> Ptr;
    pub(crate) fn Z3_mk_store(c: Ptr, array: Ptr, at: Ptr, value: Ptr) -> Ptr;
    pub(crate) fn Z3_mk_const_array(c: Ptr, domain: Ptr, value: Ptr) -> Ptr;
    pub(crate) fn Z3_simplify(c: Ptr, term: Ptr) -> Ptr;
    pub(crate) fn Z3_mk_uninterpreted_sort(c: Ptr, name: Ptr) -> Ptr;
    pub(crate) fn Z3_mk_datatype_sort(c: Ptr, name: Ptr, count: c_uint, parameters: *const Ptr) -> Ptr;
    pub(crate) fn Z3_mk_constructor(
        c: Ptr,
        name: Ptr,
        recognizer: Ptr,
        count: c_uint,
        fields: *const Ptr,
        sorts: *const Ptr,
        references: *mut c_uint,
    ) -> Ptr;
    pub(crate) fn Z3_mk_constructor_list(c: Ptr, count: c_uint, constructors: *const Ptr) -> Ptr;
    pub(crate) fn Z3_mk_datatypes(c: Ptr, count: c_uint, names: *const Ptr, sorts: *mut Ptr, lists: *mut Ptr);
    pub(crate) fn Z3_query_constructor(
        c: Ptr,
        constructor: Ptr,
        count: c_uint,
        function: *mut Ptr,
        tester: *mut Ptr,
        accessors: *mut Ptr,
    );
    pub(crate) fn Z3_del_constructor(c: Ptr, constructor: Ptr);
    pub(crate) fn Z3_del_constructor_list(c: Ptr, list: Ptr);
    pub(crate) fn Z3_get_sort(c: Ptr, term: Ptr) -> Ptr;

    pub(crate) fn Z3_mk_func_decl(c: Ptr, name: Ptr, count: c_uint, domain: *const Ptr, range: Ptr) -> Ptr;
    pub(crate) fn Z3_mk_fresh_func_decl(
        c: Ptr,
        prefix: *const c_char,
        count: c_uint,
        domain: *const Ptr,
        range: Ptr,
    ) -> Ptr;
    pub(crate) fn Z3_mk_rec_func_decl(c: Ptr, name: Ptr, count: c_uint, domain: *const Ptr, range: Ptr) -> Ptr;
    pub(crate) fn Z3_add_rec_def(c: Ptr, function: Ptr, count: c_uint, parameters: *mut Ptr, body: Ptr);
    pub(crate) fn Z3_mk_app(c: Ptr, function: Ptr, count: c_uint, arguments: *const Ptr) -> Ptr;
    pub(crate) fn Z3_is_app(c: Ptr, term: Ptr) -> bool;
    pub(crate) fn Z3_is_string(c: Ptr, term: Ptr) -> bool;
    pub(crate) fn Z3_get_ast_kind(c: Ptr, term: Ptr) -> c_int;
    pub(crate) fn Z3_get_quantifier_body(c: Ptr, term: Ptr) -> Ptr;
    pub(crate) fn Z3_get_app_decl(c: Ptr, term: Ptr) -> Ptr;
    pub(crate) fn Z3_get_app_num_args(c: Ptr, term: Ptr) -> c_uint;
    pub(crate) fn Z3_get_app_arg(c: Ptr, term: Ptr, at: c_uint) -> Ptr;
    pub(crate) fn Z3_get_decl_kind(c: Ptr, function: Ptr) -> c_uint;
    pub(crate) fn Z3_mk_const(c: Ptr, name: Ptr, sort: Ptr) -> Ptr;
    pub(crate) fn Z3_mk_fresh_const(c: Ptr, prefix: *const c_char, sort: Ptr) -> Ptr;
    pub(crate) fn Z3_substitute(c: Ptr, term: Ptr, count: c_uint, from: *const Ptr, to: *const Ptr) -> Ptr;
    pub(crate) fn Z3_mk_pattern(c: Ptr, count: c_uint, terms: *const Ptr) -> Ptr;
    pub(crate) fn Z3_mk_forall_const(
        c: Ptr,
        weight: c_uint,
        count: c_uint,
        bound: *const Ptr,
        pattern_count: c_uint,
        patterns: *const Ptr,
        body: Ptr,
    ) -> Ptr;
    pub(crate) fn Z3_mk_exists_const(
        c: Ptr,
        weight: c_uint,
        count: c_uint,
        bound: *const Ptr,
        pattern_count: c_uint,
        patterns: *const Ptr,
        body: Ptr,
    ) -> Ptr;

    pub(crate) fn Z3_mk_true(c: Ptr) -> Ptr;
    pub(crate) fn Z3_mk_false(c: Ptr) -> Ptr;
    pub(crate) fn Z3_mk_numeral(c: Ptr, digits: *const c_char, sort: Ptr) -> Ptr;
    pub(crate) fn Z3_mk_string(c: Ptr, text: *const c_char) -> Ptr;
    pub(crate) fn Z3_mk_not(c: Ptr, a: Ptr) -> Ptr;
    pub(crate) fn Z3_mk_and(c: Ptr, count: c_uint, arguments: *const Ptr) -> Ptr;
    pub(crate) fn Z3_mk_or(c: Ptr, count: c_uint, arguments: *const Ptr) -> Ptr;
    pub(crate) fn Z3_mk_implies(c: Ptr, a: Ptr, b: Ptr) -> Ptr;
    pub(crate) fn Z3_mk_eq(c: Ptr, a: Ptr, b: Ptr) -> Ptr;
    pub(crate) fn Z3_mk_distinct(c: Ptr, count: c_uint, arguments: *const Ptr) -> Ptr;
    pub(crate) fn Z3_mk_ite(c: Ptr, test: Ptr, then: Ptr, otherwise: Ptr) -> Ptr;
    pub(crate) fn Z3_mk_add(c: Ptr, count: c_uint, arguments: *const Ptr) -> Ptr;
    pub(crate) fn Z3_mk_sub(c: Ptr, count: c_uint, arguments: *const Ptr) -> Ptr;
    pub(crate) fn Z3_mk_mul(c: Ptr, count: c_uint, arguments: *const Ptr) -> Ptr;
    pub(crate) fn Z3_mk_unary_minus(c: Ptr, a: Ptr) -> Ptr;
    pub(crate) fn Z3_mk_div(c: Ptr, a: Ptr, b: Ptr) -> Ptr;
    pub(crate) fn Z3_mk_mod(c: Ptr, a: Ptr, b: Ptr) -> Ptr;
    pub(crate) fn Z3_mk_lt(c: Ptr, a: Ptr, b: Ptr) -> Ptr;
    pub(crate) fn Z3_mk_le(c: Ptr, a: Ptr, b: Ptr) -> Ptr;
    pub(crate) fn Z3_mk_gt(c: Ptr, a: Ptr, b: Ptr) -> Ptr;
    pub(crate) fn Z3_mk_ge(c: Ptr, a: Ptr, b: Ptr) -> Ptr;
    pub(crate) fn Z3_mk_int_to_str(c: Ptr, a: Ptr) -> Ptr;
    pub(crate) fn Z3_mk_str_to_int(c: Ptr, a: Ptr) -> Ptr;
    pub(crate) fn Z3_mk_seq_concat(c: Ptr, count: c_uint, arguments: *const Ptr) -> Ptr;
    pub(crate) fn Z3_mk_seq_length(c: Ptr, a: Ptr) -> Ptr;
    pub(crate) fn Z3_mk_seq_nth(c: Ptr, a: Ptr, at: Ptr) -> Ptr;
    pub(crate) fn Z3_mk_seq_at(c: Ptr, a: Ptr, at: Ptr) -> Ptr;
    pub(crate) fn Z3_mk_seq_unit(c: Ptr, a: Ptr) -> Ptr;
    pub(crate) fn Z3_mk_seq_contains(c: Ptr, a: Ptr, b: Ptr) -> Ptr;
    pub(crate) fn Z3_mk_seq_index(c: Ptr, a: Ptr, b: Ptr, from: Ptr) -> Ptr;
    pub(crate) fn Z3_mk_seq_prefix(c: Ptr, prefix: Ptr, a: Ptr) -> Ptr;
    pub(crate) fn Z3_mk_seq_suffix(c: Ptr, suffix: Ptr, a: Ptr) -> Ptr;
    pub(crate) fn Z3_mk_seq_extract(c: Ptr, a: Ptr, from: Ptr, length: Ptr) -> Ptr;

    pub(crate) fn Z3_mk_solver(c: Ptr) -> Ptr;
    pub(crate) fn Z3_mk_simple_solver(c: Ptr) -> Ptr;
    pub(crate) fn Z3_solver_inc_ref(c: Ptr, s: Ptr);
    pub(crate) fn Z3_solver_dec_ref(c: Ptr, s: Ptr);
    pub(crate) fn Z3_mk_params(c: Ptr) -> Ptr;
    pub(crate) fn Z3_params_inc_ref(c: Ptr, p: Ptr);
    pub(crate) fn Z3_params_dec_ref(c: Ptr, p: Ptr);
    pub(crate) fn Z3_params_set_bool(c: Ptr, p: Ptr, name: Ptr, value: bool);
    pub(crate) fn Z3_params_set_uint(c: Ptr, p: Ptr, name: Ptr, value: c_uint);
    pub(crate) fn Z3_params_set_symbol(c: Ptr, p: Ptr, name: Ptr, value: Ptr);
    pub(crate) fn Z3_solver_set_params(c: Ptr, s: Ptr, p: Ptr);
    pub(crate) fn Z3_solver_get_statistics(c: Ptr, s: Ptr) -> Ptr;
    pub(crate) fn Z3_stats_inc_ref(c: Ptr, stats: Ptr);
    pub(crate) fn Z3_stats_dec_ref(c: Ptr, stats: Ptr);
    pub(crate) fn Z3_stats_size(c: Ptr, stats: Ptr) -> c_uint;
    pub(crate) fn Z3_stats_get_key(c: Ptr, stats: Ptr, at: c_uint) -> *const c_char;
    pub(crate) fn Z3_stats_is_uint(c: Ptr, stats: Ptr, at: c_uint) -> bool;
    pub(crate) fn Z3_stats_get_uint_value(c: Ptr, stats: Ptr, at: c_uint) -> c_uint;
    pub(crate) fn Z3_stats_get_double_value(c: Ptr, stats: Ptr, at: c_uint) -> f64;
    pub(crate) fn Z3_solver_assert(c: Ptr, s: Ptr, term: Ptr);
    pub(crate) fn Z3_solver_check(c: Ptr, s: Ptr) -> c_int;
    pub(crate) fn Z3_solver_get_model(c: Ptr, s: Ptr) -> Ptr;
    pub(crate) fn Z3_solver_get_reason_unknown(c: Ptr, s: Ptr) -> *const c_char;
    pub(crate) fn Z3_model_inc_ref(c: Ptr, m: Ptr);
    pub(crate) fn Z3_model_dec_ref(c: Ptr, m: Ptr);
    pub(crate) fn Z3_model_eval(c: Ptr, m: Ptr, term: Ptr, completion: bool, value: *mut Ptr) -> bool;
    pub(crate) fn Z3_ast_to_string(c: Ptr, term: Ptr) -> *const c_char;
}
