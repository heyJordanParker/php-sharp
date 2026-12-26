# Gives a copy of deno_core a second page on the same V8 isolate, and the engine a switch (REALM) to use it.
import pathlib, sys
core, main, out = (pathlib.Path(a) for a in sys.argv[1:])
p = core / 'runtime/jsruntime.rs'
s = p.read_text()
if 'new_page_realm' not in s:
    s += '''
impl JsRuntime {
  /// Prototype: a new main context from the snapshot on the same isolate, for the next page.
  pub fn new_page_realm(&mut self, snapshot: &'static [u8], loader: Rc<dyn ModuleLoader>) {
    let (_, sidecar) = crate::runtime::snapshot::deconstruct(snapshot);
    let context_state = self.inner.main_realm.0.context_state.clone();
    let state_rc: Rc<JsRuntimeState> = self.inner.state.0.deref().clone();
    let (context, snapshotted) = {
      v8::scope!(let scope, &mut *self.inner.v8_isolate);
      let context = create_context(scope, &[], &[], true);
      let data = crate::runtime::snapshot::load_snapshotted_data_from_snapshot(scope, context, sidecar);
      (v8::Global::new(scope, context), data)
    };
    let realm = {
      v8::scope_with_context!(scope, &mut *self.inner.v8_isolate, &context);
      let local = v8::Local::new(scope, &context);
      unsafe {
        local.set_aligned_pointer_in_embedder_data(
          super::jsrealm::CONTEXT_STATE_SLOT_INDEX,
          Rc::into_raw(context_state.clone()) as *mut c_void,
        );
      }
      let module_map = Rc::new(ModuleMap::new(loader, state_rc.source_mapper.clone(), context_state.exception_state.clone(), false));
      let (data, mut store) = snapshotted;
      *context_state.exception_state.js_handled_promise_rejection_cb.borrow_mut() =
        data.js_handled_promise_rejection_cb.map(|cb| store.get(scope, cb));
      module_map.update_with_snapshotted_data(scope, &mut store, data.module_map_data);
      if let Some(index) = data.ext_import_meta_proto {
        *context_state.ext_import_meta_proto.borrow_mut() = Some(store.get(scope, index));
      }
      unsafe {
        local.set_aligned_pointer_in_embedder_data(
          super::jsrealm::MODULE_MAP_SLOT_INDEX,
          Rc::into_raw(module_map.clone()) as *mut c_void,
        );
      }
      JsRealm::new(JsRealmInner::new(context_state.clone(), context.clone(), module_map, state_rc.function_templates.clone()))
    };
    self.inner.main_realm = ManuallyDrop::new(realm);
    let realm = JsRealm::clone(&self.inner.main_realm);
    self.store_js_callbacks(&realm, false);
  }
}
'''
    p.write_text(s)
s = main.read_text()
def put(old, new):
    global s
    assert old in s, old
    s = s.replace(old, new, 1)
put('thread_local! { static CACHE:', 'thread_local! { static KEPT: RefCell<Option<JsRuntime>> = const { RefCell::new(None) }; }\nthread_local! { static CACHE:')
put('''    let mut runtime = JsRuntime::new(RuntimeOptions {''', '''    let mut runtime = match KEPT.take() {
        Some(mut kept) => {
            kept.new_page_realm(snapshot, Rc::new(Modules(mirror.clone())));
            kept
        }
        None => JsRuntime::new(RuntimeOptions {''')
put('''        ..Default::default()
    });
    if let Ok(seconds)''', '''        ..Default::default()
    }),
    };
    if let Ok(seconds)''')
put('    drop(runtime);\n    PAGE.set(None);', '    if std::env::var_os("REALM").is_some() { KEPT.set(Some(runtime)) } else { drop(runtime) }\n    PAGE.set(None);')
put('std::fs::write(format!("{dir}/engine.txt"), &text).unwrap();', 'std::fs::write(format!("{dir}/engine.txt"), &text).unwrap();\n    let second = tokio.block_on(open(&mirror, snapshot, &fonts)).unwrap();\n    std::fs::write(format!("{dir}/engine.txt"), &second).unwrap();')
assert "Duration::from_secs(5) {" in s
s = s.replace("Duration::from_secs(5) {", "Duration::from_secs(900) {")
out.write_text(s)
