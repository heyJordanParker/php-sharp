//! The calls an extension host answers.

use std::fmt::Debug;
use std::fmt::Display;

use crate::Value;
use crate::WorkerError;

/// Answers the codebase queries a worker asks while it serves a request.
pub trait WorkerRequestHandler {
    /// Answers one query.
    ///
    /// # Errors
    ///
    /// Returns why the query failed, which the worker receives as an exception.
    fn handle(&mut self, query: &[Value]) -> Result<Vec<Value>, Vec<u8>>;
}

impl<F> WorkerRequestHandler for F
where
    F: FnMut(&[Value]) -> Result<Vec<Value>, Vec<u8>>,
{
    fn handle(&mut self, query: &[Value]) -> Result<Vec<Value>, Vec<u8>> {
        self(query)
    }
}

/// One extension host, which the analyzer and the linter send their requests to.
pub trait ExtensionHost: Debug + Send + Sync {
    /// Sends `request`, a message of values, to the host's worker in every interpreter, this thread's now and each other
    /// one before its next request, and returns this thread's response.
    ///
    /// # Errors
    ///
    /// Returns an error when the interpreter can't be made ready or the worker fails the request.
    fn broadcast(&self, request: &[Value]) -> Result<Vec<Value>, WorkerError>;

    /// Sends `requests` in order as [`Self::broadcast`] sends one, and keeps each as a bootstrap. Those of a `group`
    /// replace the ones an earlier sequence of that group sent, so an interpreter that starts later receives only the
    /// latest.
    ///
    /// # Errors
    ///
    /// Returns an error when the interpreter can't be made ready or the worker fails a request.
    fn broadcast_sequence(&self, group: Option<u64>, requests: &[Vec<Value>]) -> Result<Vec<Vec<Value>>, WorkerError>;

    /// Sends `request`, a message of values, to the host's worker in the calling thread's interpreter, answering its
    /// codebase queries with `handler`. `running` names the request for its deadline's error, unless the worker names
    /// the unit it started.
    ///
    /// # Errors
    ///
    /// Returns an error when the interpreter can't be made ready, the worker fails the request, or the request runs past
    /// its deadline.
    fn request(
        &self,
        request: Vec<Value>,
        running: Option<&dyn Display>,
        handler: &mut dyn WorkerRequestHandler,
    ) -> Result<Vec<Value>, WorkerError>;

    /// Takes in that the compiled files of `classes`, each a lowercase class name, changed: each interpreter that loaded
    /// one starts again before its next request, since PHP declares a class once.
    fn reload_holding(&self, classes: &[&[u8]]);

    /// Has the host's worker reducers run when mago stops the hosts.
    fn enable_worker_reduction(&self);

    /// Runs the host's worker reducers now, over what each interpreter gathered since its last collection, and returns
    /// the issues they reported, as the analyzer protocol writes them, or none when no extension of the host has a
    /// reducer.
    ///
    /// # Errors
    ///
    /// Returns an error when an interpreter can't collect, the reducing one can't be made ready, or a reducer fails.
    fn reduce(&self) -> Result<Vec<Value>, WorkerError>;
}

impl ExtensionHost for Box<dyn ExtensionHost> {
    fn broadcast(&self, request: &[Value]) -> Result<Vec<Value>, WorkerError> {
        (**self).broadcast(request)
    }

    fn broadcast_sequence(&self, group: Option<u64>, requests: &[Vec<Value>]) -> Result<Vec<Vec<Value>>, WorkerError> {
        (**self).broadcast_sequence(group, requests)
    }

    fn request(
        &self,
        request: Vec<Value>,
        running: Option<&dyn Display>,
        handler: &mut dyn WorkerRequestHandler,
    ) -> Result<Vec<Value>, WorkerError> {
        (**self).request(request, running, handler)
    }

    fn reload_holding(&self, classes: &[&[u8]]) {
        (**self).reload_holding(classes);
    }

    fn enable_worker_reduction(&self) {
        (**self).enable_worker_reduction();
    }

    fn reduce(&self) -> Result<Vec<Value>, WorkerError> {
        (**self).reduce()
    }
}
