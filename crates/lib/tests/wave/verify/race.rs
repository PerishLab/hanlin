use super::lab::Lab;
use hanlin::board::Order;
use hanlin::error::Outcome;
use hanlin::store::Store;
use std::thread;
use tempfile::tempdir;

#[test]
fn race() -> Outcome<()> {
    let dir = tempdir().expect("tempdir");
    let case = Store::mutate(dir.path(), |store| Lab(store).stalled())?;
    let path = dir.path().to_path_buf();
    let review = case.review;
    let substitute = case.substitute;
    let left = path.clone();
    let right = path.clone();
    let first = thread::spawn(move || {
        Store::mutate(&left, |store| Lab(store).order(review, substitute, "once"))
    });
    let second = thread::spawn(move || {
        Store::mutate(&right, |store| {
            Lab(store).order(review, substitute, "twice")
        })
    });
    let first = first.join().expect("first thread");
    let second = second.join().expect("second thread");
    let wins = usize::from(first.is_ok()) + usize::from(second.is_ok());
    assert_eq!(wins, 1);
    let book = Store::read(&path)?;
    assert_eq!(book.ledger().reliefs.len(), 1);
    let saved = book.ledger().reliefs[0].clone();
    let replayed = Store::mutate(&path, |store| {
        Lab(store).0.relieve(Order {
            obligation: review,
            substitute,
            reason: saved.reason.clone(),
            key: saved.key.clone(),
        })
    })?;
    assert_eq!(replayed.id, saved.id);
    assert_eq!(
        Store::read(&path)?.ledger().revision,
        book.ledger().revision
    );
    Ok(())
}
