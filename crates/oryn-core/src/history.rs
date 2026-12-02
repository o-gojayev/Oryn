use std::path::PathBuf;

pub const LIST_LEN: usize = 15;

pub fn nearest(stack: &[PathBuf]) -> Vec<PathBuf> {
    stack.iter().rev().take(LIST_LEN).cloned().collect()
}

pub fn step(
    from: &mut Vec<PathBuf>,
    to: &mut Vec<PathBuf>,
    here: Option<PathBuf>,
    count: usize,
) -> Option<PathBuf> {
    if count == 0 || count > from.len() {
        return None;
    }
    let mut passed = from.split_off(from.len() - count);
    let target = passed.remove(0);
    to.extend(here);
    to.extend(passed.into_iter().rev());
    Some(target)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn paths(names: &[&str]) -> Vec<PathBuf> {
        names.iter().map(PathBuf::from).collect()
    }

    #[test]
    fn the_list_is_nearest_first_and_capped() {
        let stack: Vec<PathBuf> = (0..20).map(|i| PathBuf::from(format!("d{i}"))).collect();
        let list = nearest(&stack);
        assert_eq!(list.len(), LIST_LEN);
        assert_eq!(list[0], PathBuf::from("d19"));
        assert_eq!(list[14], PathBuf::from("d5"));
        assert_eq!(nearest(&paths(&["a", "b"])), paths(&["b", "a"]));
        assert!(nearest(&[]).is_empty());
    }

    #[test]
    fn stepping_n_moves_like_n_single_steps() {
        let start = (paths(&["a", "b", "c", "d"]), paths(&["z"]));
        for count in 1..=4 {
            let (mut back, mut forward) = start.clone();
            let mut here = Some(PathBuf::from("e"));
            let mut one_by_one = None;
            let (mut back_one, mut forward_one) = start.clone();
            for _ in 0..count {
                let target = step(&mut back_one, &mut forward_one, here.take(), 1).unwrap();
                here = Some(target.clone());
                one_by_one = Some(target);
            }
            let jumped = step(&mut back, &mut forward, Some(PathBuf::from("e")), count);
            assert_eq!(jumped, one_by_one);
            assert_eq!(back, back_one);
            assert_eq!(forward, forward_one);
        }
    }

    #[test]
    fn the_skipped_folders_end_up_nearest_first_in_the_other_stack() {
        let mut back = paths(&["a", "b", "c", "d"]);
        let mut forward = Vec::new();
        let target = step(&mut back, &mut forward, Some(PathBuf::from("e")), 3);
        assert_eq!(target, Some(PathBuf::from("b")));
        assert_eq!(back, paths(&["a"]));
        assert_eq!(nearest(&forward), paths(&["c", "d", "e"]));
    }

    #[test]
    fn a_pane_still_loading_adds_nothing_to_the_other_stack() {
        let mut back = paths(&["a", "b"]);
        let mut forward = Vec::new();
        assert_eq!(
            step(&mut back, &mut forward, None, 2),
            Some(PathBuf::from("a"))
        );
        assert_eq!(forward, paths(&["b"]));
    }

    #[test]
    fn zero_or_too_many_steps_change_nothing() {
        let mut back = paths(&["a"]);
        let mut forward = Vec::new();
        assert_eq!(step(&mut back, &mut forward, Some("x".into()), 0), None);
        assert_eq!(step(&mut back, &mut forward, Some("x".into()), 2), None);
        assert_eq!(back, paths(&["a"]));
        assert!(forward.is_empty());
    }
}
