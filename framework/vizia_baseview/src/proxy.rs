use std::collections::VecDeque;
use std::sync::{Arc, Mutex};
use vizia_core::context::EventProxy;
use vizia_core::events::Event;

/// Each window owns its inbox. Entity IDs are local to a Vizia context and
/// cannot identify the destination window in a process-global event queue.
#[derive(Clone)]
pub(crate) struct BaseviewProxy(Arc<Mutex<Option<VecDeque<Event>>>>);

impl Default for BaseviewProxy {
    fn default() -> Self {
        Self(Arc::new(Mutex::new(Some(VecDeque::new()))))
    }
}
impl BaseviewProxy {
    pub(crate) fn pop(&self) -> Option<Event> {
        self.0.lock().unwrap().as_mut()?.pop_front()
    }
    pub(crate) fn close(&self) {
        *self.0.lock().unwrap() = None;
    }
}

impl EventProxy for BaseviewProxy {
    fn send(&self, event: Event) -> Result<(), ()> {
        let mut inbox = self.0.lock().unwrap();
        inbox.as_mut().ok_or(())?.push_back(event);
        Ok(())
    }

    fn make_clone(&self) -> Box<dyn EventProxy> {
        Box::new(self.clone())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn windows_have_separate_inboxes_and_closed_proxies_fail() {
        let first = BaseviewProxy::default();
        let second = BaseviewProxy::default();
        let first_worker = first.clone();
        first_worker.send(Event::new(1_u32)).unwrap();
        second.send(Event::new(2_u32)).unwrap();
        let mut first_value = 0;
        first
            .pop()
            .unwrap()
            .map(|value: &u32, _| first_value = *value);
        assert_eq!(first_value, 1);
        assert!(first.pop().is_none());
        let mut second_value = 0;
        second
            .pop()
            .unwrap()
            .map(|value: &u32, _| second_value = *value);
        assert_eq!(second_value, 2);
        first.close();
        assert!(first_worker.send(Event::new(3_u32)).is_err());
        assert!(second.send(Event::new(4_u32)).is_ok());
    }
}
