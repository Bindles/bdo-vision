//! One ordered parallel map for independent, bounded OCR jobs.

use crate::{Error, Result};

/// Run `run` once per item on its own scoped thread and return the values in
/// item order. A panic becomes an error; the first error in item order wins,
/// so pass 1 or crop 1 reports before a later failure. The scope joins every
/// worker, including after an early error.
pub(crate) fn ordered<T, R>(items: Vec<T>, run: impl Fn(T) -> Result<R> + Sync) -> Result<Vec<R>>
where
    T: Send,
    R: Send,
{
    let results = std::thread::scope(|scope| {
        let handles: Vec<_> = items
            .into_iter()
            .map(|item| {
                let run = &run;
                scope.spawn(move || run(item))
            })
            .collect();
        handles
            .into_iter()
            .map(|handle| {
                handle
                    .join()
                    .map_err(|_| Error::unavailable("OCR worker panicked"))
            })
            .collect::<Vec<_>>()
    });
    let mut values = Vec::with_capacity(results.len());
    for result in results {
        values.push(result??);
    }
    Ok(values)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::time::Duration;

    #[test]
    fn values_keep_item_order() {
        let values = ordered(vec![3, 1, 2], |value| Ok(value * 2)).unwrap();
        assert_eq!(values, vec![6, 2, 4]);
    }

    #[test]
    fn the_first_error_in_item_order_wins() {
        let error = ordered(vec![1, 2, 3], |value| -> Result<()> {
            if value == 1 {
                Err(Error::invalid("first"))
            } else {
                Err(Error::invalid("later"))
            }
        })
        .unwrap_err();
        assert!(error.to_string().contains("first"));
    }

    #[test]
    fn empty_input_runs_nothing() {
        let values = ordered(Vec::<u8>::new(), |_| -> Result<()> {
            panic!("must not run");
        })
        .unwrap();
        assert!(values.is_empty());
    }

    #[test]
    fn two_items_are_in_flight_together() {
        let active = AtomicUsize::new(0);
        let peak = AtomicUsize::new(0);
        ordered(vec![0, 1], |_| {
            let now = active.fetch_add(1, Ordering::SeqCst) + 1;
            peak.fetch_max(now, Ordering::SeqCst);
            std::thread::sleep(Duration::from_millis(150));
            active.fetch_sub(1, Ordering::SeqCst);
            Ok(())
        })
        .unwrap();
        assert_eq!(peak.load(Ordering::SeqCst), 2);
    }
}
