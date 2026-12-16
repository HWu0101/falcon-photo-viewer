//! A LIST WRITTEN INTO THE WINDOW WITHOUT MAKING ITS ROWS AGAIN. Slint 1.17 destroys and makes again every element of a
//! `for` when its model is replaced (`VecModel::set_vec`, or a new model on the property), and with them their hover,
//! their animations and their place in the renderer's caches. [`write`] brings a `VecModel` to a new list with the
//! fewest changes a person's eye could follow: a row whose key is in both lists keeps its element and has its values
//! written in place (only when they differ), a new key's row is made where it stands, a key that left has its row
//! dropped. Rows that keep their keys in the same order (an event added at the top, a dismissed one, the next photo's
//! details of the same kinds) therefore make and drop only the rows that came and went.
//!
//! Where the keys cannot be followed (a key twice in one list, or the kept keys in another order), the list is written
//! row by row in place and only its end is grown or cut: still no row of the shorter length is made again. Where no
//! row is kept (the first fill, a list emptied, every key new), the list is replaced whole, which is the same work.
//!
//! The recorder for late pictures counts what it does: `list_rebuilds` for a list replaced whole, `list_rows` for the
//! rows made.

use std::collections::HashSet;
use std::hash::Hash;

use slint::{Model, VecModel};

/// What one [`write`] did to the model: rows whose values were written in place, rows made, rows dropped.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Written {
    pub(crate) written: usize,
    pub(crate) made: usize,
    pub(crate) dropped: usize,
}

/// Brings `model` to `rows`, each row known by `key` (see the module's comment).
pub(crate) fn write<T, K>(model: &VecModel<T>, rows: Vec<T>, key: impl Fn(&T) -> K) -> Written
where
    T: Clone + PartialEq + 'static,
    K: Eq + Hash,
{
    let old: Vec<K> = model.iter().map(|r| key(&r)).collect();
    let new: Vec<K> = rows.iter().map(&key).collect();
    let old_set: HashSet<&K> = old.iter().collect();
    let new_set: HashSet<&K> = new.iter().collect();
    let followed = old_set.len() == old.len()
        && new_set.len() == new.len()
        && old.iter().filter(|k| new_set.contains(k)).eq(new.iter().filter(|k| old_set.contains(k)));
    let mut done = Written::default();
    if old.is_empty() || !new.iter().any(|k| old_set.contains(k)) {
        done.made = rows.len();
        done.dropped = old.len();
        crate::late_frames::count!("list_rebuilds"); // the recorder for late pictures: a whole list made again, and its rows
        crate::late_frames::count!("list_rows", rows.len());
        model.set_vec(rows);
        return done;
    }
    if !followed {
        return in_place(model, rows);
    }
    let (mut i, mut at) = (0usize, 0usize);
    for (row, k) in rows.into_iter().zip(&new) {
        while i < old.len() && !new_set.contains(&old[i]) {
            model.remove(at);
            done.dropped += 1;
            i += 1;
        }
        if i < old.len() && old[i] == *k {
            if model.row_data(at).as_ref() != Some(&row) {
                model.set_row_data(at, row);
                done.written += 1;
            }
            i += 1;
        } else {
            model.insert(at, row);
            done.made += 1;
        }
        at += 1;
    }
    while model.row_count() > at {
        model.remove(at);
        done.dropped += 1;
    }
    crate::late_frames::count!("list_rows", done.made);
    done
}

/// Row by row in place, the end grown or cut.
fn in_place<T: Clone + PartialEq + 'static>(model: &VecModel<T>, rows: Vec<T>) -> Written {
    let mut done = Written::default();
    let n = rows.len();
    for (at, row) in rows.into_iter().enumerate() {
        if at < model.row_count() {
            if model.row_data(at).as_ref() != Some(&row) {
                model.set_row_data(at, row);
                done.written += 1;
            }
        } else {
            model.push(row);
            done.made += 1;
        }
    }
    while model.row_count() > n {
        model.remove(n);
        done.dropped += 1;
    }
    crate::late_frames::count!("list_rows", done.made);
    done
}
