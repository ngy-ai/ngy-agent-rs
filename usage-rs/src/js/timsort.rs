//! The port of V8's TimSort: the merge policy behind \Array.prototype.sort\.
//!
//! It is a self-contained algorithm — 500 lines of runs, galloping and merge
//! collapse — and the only reason it is Rust at all is that \sorted()\ in the
//! Python module has to produce V8's order, ties included.

pub(super) const MIN_GALLOP: usize = 7;

pub(super) enum MergeEnd {
    Done,
    CopyLast,
}

pub(super) struct TimSort<'a> {
    pub(super) cmp: &'a mut dyn FnMut(usize, usize) -> f64,
    pub(super) min_gallop: usize,
    pub(super) runs: Vec<(usize, usize)>,
}

impl TimSort<'_> {
    pub(super) fn lt(&mut self, a: usize, b: usize) -> bool {
        (self.cmp)(a, b) < 0.0
    }

    pub(super) fn sort(&mut self, a: &mut [usize]) {
        let n = a.len();
        let min_run = {
            let (mut n, mut r) = (n, 0);
            while n >= 64 {
                r |= n & 1;
                n >>= 1;
            }
            n + r
        };
        let (mut low, mut remaining) = (0, n);
        while remaining != 0 {
            let mut run = self.count_run(a, low, low + remaining);
            if run < min_run {
                let forced = min_run.min(remaining);
                self.binary_insertion(a, low, low + run, low + forced);
                run = forced;
            }
            self.runs.push((low, run));
            self.merge_collapse(a);
            low += run;
            remaining -= run;
        }
        while self.runs.len() > 1 {
            let mut i = self.runs.len() - 2;
            if i > 0 && self.runs[i - 1].1 < self.runs[i + 1].1 {
                i -= 1;
            }
            self.merge_at(a, i);
        }
    }

    pub(super) fn count_run(&mut self, a: &mut [usize], first: usize, high: usize) -> usize {
        let low = first + 1;
        if low == high {
            return 1;
        }
        let mut run = 2;
        let descending = self.lt(a[low], a[low - 1]);
        let mut previous = a[low];
        for &current in &a[low + 1..high] {
            let less = self.lt(current, previous);
            if descending != less {
                break;
            }
            previous = current;
            run += 1;
        }
        if descending {
            a[first..first + run].reverse();
        }
        run
    }

    pub(super) fn binary_insertion(
        &mut self,
        a: &mut [usize],
        low: usize,
        start: usize,
        high: usize,
    ) {
        let start = if low == start { start + 1 } else { start };
        for at in start..high {
            let pivot = a[at];
            let (mut left, mut right) = (low, at);
            while left < right {
                let mid = left + ((right - left) >> 1);
                if self.lt(pivot, a[mid]) {
                    right = mid;
                } else {
                    left = mid + 1;
                }
            }
            a.copy_within(left..at, left + 1);
            a[left] = pivot;
        }
    }

    pub(super) fn invariant(&self, n: usize) -> bool {
        n < 2 || self.runs[n - 2].1 > self.runs[n - 1].1 + self.runs[n].1
    }

    pub(super) fn merge_collapse(&mut self, a: &mut [usize]) {
        while self.runs.len() > 1 {
            let mut n = self.runs.len() - 2;
            if !self.invariant(n + 1) || !self.invariant(n) {
                if self.runs[n - 1].1 < self.runs[n + 1].1 {
                    n -= 1;
                }
                self.merge_at(a, n);
            } else if self.runs[n].1 <= self.runs[n + 1].1 {
                self.merge_at(a, n);
            } else {
                break;
            }
        }
    }

    pub(super) fn merge_at(&mut self, a: &mut [usize], i: usize) {
        let (base_a, len_a) = self.runs[i];
        let (base_b, len_b) = self.runs[i + 1];
        self.runs[i].1 = len_a + len_b;
        self.runs.remove(i + 1);
        let k = self.gallop_right(a, a[base_b], base_a, len_a, 0);
        let (base_a, len_a) = (base_a + k, len_a - k);
        if len_a == 0 {
            return;
        }
        let len_b = self.gallop_left(a, a[base_a + len_a - 1], base_b, len_b, len_b - 1);
        if len_b == 0 {
            return;
        }
        if len_a <= len_b {
            self.merge_low(a, base_a, len_a, base_b, len_b);
        } else {
            self.merge_high(a, base_a, len_a, base_b, len_b);
        }
    }

    pub(super) fn gallop_left(
        &mut self,
        array: &[usize],
        key: usize,
        base: usize,
        length: usize,
        hint: usize,
    ) -> usize {
        let (mut last, mut offset) = (0, 1);
        let (mut lo, mut hi);
        if self.lt(array[base + hint], key) {
            let max = length - hint;
            while offset < max {
                if !self.lt(array[base + hint + offset], key) {
                    break;
                }
                last = offset;
                offset = (offset << 1) + 1;
            }
            offset = offset.min(max);
            lo = last + hint + 1;
            hi = offset + hint;
        } else {
            let max = hint + 1;
            while offset < max {
                if self.lt(array[base + hint - offset], key) {
                    break;
                }
                last = offset;
                offset = (offset << 1) + 1;
            }
            offset = offset.min(max);
            lo = hint + 1 - offset;
            hi = hint - last;
        }
        while lo < hi {
            let m = lo + ((hi - lo) >> 1);
            if self.lt(array[base + m], key) {
                lo = m + 1;
            } else {
                hi = m;
            }
        }
        hi
    }

    pub(super) fn gallop_right(
        &mut self,
        array: &[usize],
        key: usize,
        base: usize,
        length: usize,
        hint: usize,
    ) -> usize {
        let (mut last, mut offset) = (0, 1);
        let (mut lo, mut hi);
        if self.lt(key, array[base + hint]) {
            let max = hint + 1;
            while offset < max {
                if !self.lt(key, array[base + hint - offset]) {
                    break;
                }
                last = offset;
                offset = (offset << 1) + 1;
            }
            offset = offset.min(max);
            lo = hint + 1 - offset;
            hi = hint - last;
        } else {
            let max = length - hint;
            while offset < max {
                if self.lt(key, array[base + hint + offset]) {
                    break;
                }
                last = offset;
                offset = (offset << 1) + 1;
            }
            offset = offset.min(max);
            lo = last + hint + 1;
            hi = offset + hint;
        }
        while lo < hi {
            let m = lo + ((hi - lo) >> 1);
            if self.lt(key, array[base + m]) {
                hi = m;
            } else {
                lo = m + 1;
            }
        }
        hi
    }

    pub(super) fn merge_low(
        &mut self,
        a: &mut [usize],
        base_a: usize,
        len_a: usize,
        base_b: usize,
        len_b: usize,
    ) {
        let tmp: Vec<usize> = a[base_a..base_a + len_a].to_vec();
        let (mut len_a, mut len_b) = (len_a, len_b);
        let (mut dest, mut ct, mut cb) = (base_a, 0, base_b);
        a[dest] = a[cb];
        dest += 1;
        cb += 1;
        len_b -= 1;
        let end = 'merge: {
            if len_b == 0 {
                break 'merge MergeEnd::Done;
            }
            if len_a == 1 {
                break 'merge MergeEnd::CopyLast;
            }
            let mut min_gallop = self.min_gallop;
            loop {
                let (mut wins_a, mut wins_b) = (0, 0);
                loop {
                    if self.lt(a[cb], tmp[ct]) {
                        a[dest] = a[cb];
                        dest += 1;
                        cb += 1;
                        wins_b += 1;
                        len_b -= 1;
                        wins_a = 0;
                        if len_b == 0 {
                            break 'merge MergeEnd::Done;
                        }
                        if wins_b >= min_gallop {
                            break;
                        }
                    } else {
                        a[dest] = tmp[ct];
                        dest += 1;
                        ct += 1;
                        wins_a += 1;
                        len_a -= 1;
                        wins_b = 0;
                        if len_a == 1 {
                            break 'merge MergeEnd::CopyLast;
                        }
                        if wins_a >= min_gallop {
                            break;
                        }
                    }
                }
                min_gallop += 1;
                let mut first = true;
                while wins_a >= MIN_GALLOP || wins_b >= MIN_GALLOP || first {
                    first = false;
                    min_gallop = min_gallop.saturating_sub(1).max(1);
                    self.min_gallop = min_gallop;
                    wins_a = self.gallop_right(&tmp, a[cb], ct, len_a, 0);
                    if wins_a > 0 {
                        a[dest..dest + wins_a].copy_from_slice(&tmp[ct..ct + wins_a]);
                        dest += wins_a;
                        ct += wins_a;
                        len_a -= wins_a;
                        if len_a == 1 {
                            break 'merge MergeEnd::CopyLast;
                        }
                        if len_a == 0 {
                            break 'merge MergeEnd::Done;
                        }
                    }
                    a[dest] = a[cb];
                    dest += 1;
                    cb += 1;
                    len_b -= 1;
                    if len_b == 0 {
                        break 'merge MergeEnd::Done;
                    }
                    wins_b = self.gallop_left(a, tmp[ct], cb, len_b, 0);
                    if wins_b > 0 {
                        a.copy_within(cb..cb + wins_b, dest);
                        dest += wins_b;
                        cb += wins_b;
                        len_b -= wins_b;
                        if len_b == 0 {
                            break 'merge MergeEnd::Done;
                        }
                    }
                    a[dest] = tmp[ct];
                    dest += 1;
                    ct += 1;
                    len_a -= 1;
                    if len_a == 1 {
                        break 'merge MergeEnd::CopyLast;
                    }
                }
                min_gallop += 1;
                self.min_gallop = min_gallop;
            }
        };
        match end {
            MergeEnd::Done => a[dest..dest + len_a].copy_from_slice(&tmp[ct..ct + len_a]),
            MergeEnd::CopyLast => {
                a.copy_within(cb..cb + len_b, dest);
                a[dest + len_b] = tmp[ct];
            }
        }
    }

    pub(super) fn merge_high(
        &mut self,
        a: &mut [usize],
        base_a: usize,
        len_a: usize,
        base_b: usize,
        len_b: usize,
    ) {
        let tmp: Vec<usize> = a[base_b..base_b + len_b].to_vec();
        let (mut len_a, mut len_b) = (len_a, len_b);
        let at = |i: isize| usize::try_from(i).unwrap_or(0);
        let mut dest = isize::try_from(base_b + len_b).unwrap_or(isize::MAX) - 1;
        let mut ct = isize::try_from(len_b).unwrap_or(isize::MAX) - 1;
        let mut ca = isize::try_from(base_a + len_a).unwrap_or(isize::MAX) - 1;
        let step = |n: usize| isize::try_from(n).unwrap_or(isize::MAX);
        a[at(dest)] = a[at(ca)];
        dest -= 1;
        ca -= 1;
        len_a -= 1;
        let end = 'merge: {
            if len_a == 0 {
                break 'merge MergeEnd::Done;
            }
            if len_b == 1 {
                break 'merge MergeEnd::CopyLast;
            }
            let mut min_gallop = self.min_gallop;
            loop {
                let (mut wins_a, mut wins_b) = (0, 0);
                loop {
                    if self.lt(tmp[at(ct)], a[at(ca)]) {
                        a[at(dest)] = a[at(ca)];
                        dest -= 1;
                        ca -= 1;
                        wins_a += 1;
                        len_a -= 1;
                        wins_b = 0;
                        if len_a == 0 {
                            break 'merge MergeEnd::Done;
                        }
                        if wins_a >= min_gallop {
                            break;
                        }
                    } else {
                        a[at(dest)] = tmp[at(ct)];
                        dest -= 1;
                        ct -= 1;
                        wins_b += 1;
                        len_b -= 1;
                        wins_a = 0;
                        if len_b == 1 {
                            break 'merge MergeEnd::CopyLast;
                        }
                        if wins_b >= min_gallop {
                            break;
                        }
                    }
                }
                min_gallop += 1;
                let mut first = true;
                while wins_a >= MIN_GALLOP || wins_b >= MIN_GALLOP || first {
                    first = false;
                    min_gallop = min_gallop.saturating_sub(1).max(1);
                    self.min_gallop = min_gallop;
                    let k = self.gallop_right(a, tmp[at(ct)], base_a, len_a, len_a - 1);
                    wins_a = len_a - k;
                    if wins_a > 0 {
                        dest -= step(wins_a);
                        ca -= step(wins_a);
                        a.copy_within(at(ca + 1)..at(ca + 1) + wins_a, at(dest + 1));
                        len_a -= wins_a;
                        if len_a == 0 {
                            break 'merge MergeEnd::Done;
                        }
                    }
                    a[at(dest)] = tmp[at(ct)];
                    dest -= 1;
                    ct -= 1;
                    len_b -= 1;
                    if len_b == 1 {
                        break 'merge MergeEnd::CopyLast;
                    }
                    let k = self.gallop_left(&tmp, a[at(ca)], 0, len_b, len_b - 1);
                    wins_b = len_b - k;
                    if wins_b > 0 {
                        dest -= step(wins_b);
                        ct -= step(wins_b);
                        let (to, from) = (at(dest + 1), at(ct + 1));
                        a[to..to + wins_b].copy_from_slice(&tmp[from..from + wins_b]);
                        len_b -= wins_b;
                        if len_b == 1 {
                            break 'merge MergeEnd::CopyLast;
                        }
                        if len_b == 0 {
                            break 'merge MergeEnd::Done;
                        }
                    }
                    a[at(dest)] = a[at(ca)];
                    dest -= 1;
                    ca -= 1;
                    len_a -= 1;
                    if len_a == 0 {
                        break 'merge MergeEnd::Done;
                    }
                }
                min_gallop += 1;
                self.min_gallop = min_gallop;
            }
        };
        match end {
            MergeEnd::Done => {
                if len_b > 0 {
                    let to = at(dest - (step(len_b) - 1));
                    a[to..to + len_b].copy_from_slice(&tmp[..len_b]);
                }
            }
            MergeEnd::CopyLast => {
                dest -= step(len_a);
                ca -= step(len_a);
                a.copy_within(at(ca + 1)..at(ca + 1) + len_a, at(dest + 1));
                a[at(dest)] = tmp[at(ct)];
            }
        }
    }
}
/// JS `Number.prototype.toString()` (what `${n}` and `String(n)` print): `1e+21`, `5e-324`,
/// `0` for `-0`, `NaN`, `Infinity`, and the shortest digits that read back as the same number
/// (the closest of them on a tie, as V8 picks). The digits come from serde_json's printer, several
/// times faster than `format!`.
#[allow(dead_code)]
pub fn number_to_string(x: f64) -> String {
    if x.is_nan() {
        return "NaN".into();
    }
    if x.is_infinite() {
        return if x > 0.0 { "Infinity" } else { "-Infinity" }.into();
    }
    if x == 0.0 {
        return "0".into();
    }
    if x.fract() == 0.0 && x.abs() < 9007199254740992.0 {
        return (x as i64).to_string();
    }
    let json = serde_json::to_string(&x).unwrap_or_default();
    let (sign, json) = match json.strip_prefix('-') {
        Some(rest) => ("-", rest),
        None => ("", json.as_str()),
    };
    let (mantissa, exponent) = match json.find(['e', 'E']) {
        Some(i) => (&json[..i], json[i + 1..].parse::<i64>().unwrap_or(0)),
        None => (json, 0),
    };
    let (int, frac) = mantissa.split_once('.').unwrap_or((mantissa, ""));
    let all = format!("{int}{frac}");
    let lead = all.len() - all.trim_start_matches('0').len();
    let digits = all[lead..].trim_end_matches('0');
    let k = digits.len() as i64;
    let n = int.len() as i64 - lead as i64 + exponent;
    let mut out = String::with_capacity(digits.len() + 8);
    out.push_str(sign);
    if k <= n && n <= 21 {
        out.push_str(digits);
        out.extend(std::iter::repeat_n('0', (n - k) as usize));
    } else if 0 < n && n <= 21 {
        out.push_str(&digits[..n as usize]);
        out.push('.');
        out.push_str(&digits[n as usize..]);
    } else if -6 < n && n <= 0 {
        out.push_str("0.");
        out.extend(std::iter::repeat_n('0', (-n) as usize));
        out.push_str(digits);
    } else {
        let e = n - 1;
        out.push_str(&digits[..1]);
        if k > 1 {
            out.push('.');
            out.push_str(&digits[1..]);
        }
        out.push('e');
        out.push(if e < 0 { '-' } else { '+' });
        out.push_str(&e.abs().to_string());
    }
    out
}
