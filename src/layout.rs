//! Menentukan letak dan seberapa rinci tiap modul di ruang kosong taskbar. Murni hitungan,
//! tanpa API Windows.
//!
//! Tiap sisi adalah satu barisan yang dihitung dari ujungnya: sisi kiri dari tepi kiri
//! taskbar, sisi kanan dari area tray.

use crate::config::{Position, Side};
use crate::render::Widths;

/// Dua ruang kosong: kiri tombol Start, dan antara tombol aplikasi dengan tray.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Space {
    pub left: (i32, i32),
    pub right: (i32, i32),
}

impl Space {
    fn room(&self, side: Side) -> i32 {
        let (from, to) = self.of(side);
        to - from
    }

    fn of(&self, side: Side) -> (i32, i32) {
        if side == Side::Left { self.left } else { self.right }
    }

    /// Jarak dari ujung barisan ke tepi modul yang terdekat dengannya, atau sebaliknya.
    pub fn flip(&self, side: Side, x: i32, width: i32) -> i32 {
        if side == Side::Left { x - self.left.0 } else { self.right.1 - x - width }
    }

    fn x(&self, side: Side, distance: i32, width: i32) -> i32 {
        if side == Side::Left { self.left.0 + distance } else { self.right.1 - distance - width }
    }
}

#[derive(Clone, Debug)]
pub struct Item {
    /// Lebar tiap tingkat tampilan, dari yang paling rinci. Kosong berarti sedang tidak tampil,
    /// tapi tempatnya di barisan tetap diingat.
    pub levels: Vec<Widths>,
    /// `offset` sudah dalam piksel layar.
    pub place: Option<Position>,
    /// Salah satu indikator sejenis, yang diringkas bersama supaya tampilannya seragam.
    pub twin: bool,
    /// Tingkatnya dipilih pengguna, jadi hanya diringkas kalau yang lain sudah tidak cukup.
    pub pinned: bool,
}

/// Aturan jarak dan perapian yang berlaku untuk semua modul.
#[derive(Clone, Copy, Debug)]
pub struct Rules {
    pub gap: i32,
    /// Rapikan sendiri: tanpa celah, pindah ke sisi yang lega, dan teks melebar ke ruang sisa.
    pub fit: bool,
}

impl Item {
    fn least(&self) -> i32 {
        self.levels.iter().map(|w| w.readable).min().unwrap_or(0)
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Spot {
    pub side: Side,
    pub x: i32,
    pub width: i32,
    /// Tingkat tampilan yang dipakai.
    pub level: usize,
}

/// Selisih sekecil ini masih dianggap menempel.
const SNAP: i32 = 6;

/// `None` di hasil berarti modul itu tidak tampil atau tidak kebagian ruang.
pub fn arrange(items: &[Item], space: Space, Rules { gap, fit }: Rules) -> Vec<Option<Spot>> {
    let mut left = chain(items, Side::Left);
    let mut right = chain(items, Side::Right);
    let unplaced = |i: &usize| items[*i].place.is_none() && !items[*i].levels.is_empty();
    // Yang belum punya letak ditumpuk di ujung barisan kanan, dengan urutan aslinya.
    right.extend((0..items.len()).rev().filter(unplaced));

    // Yang tidak muat di kiri pindah ke kanan, misalnya saat ikon taskbar dibuat rata kiri.
    while !fits(items, &left, space.room(Side::Left), gap) {
        right.push(take_last(items, &mut left));
    }
    // Saat versi paling ringkas pun tidak muat, yang paling jauh dari tray pindah ke sisi
    // kiri, atau dilepas.
    let mut guests = Vec::new();
    while !fits(items, &right, space.room(Side::Right), gap) {
        let farthest = take_last(items, &mut right);
        left.push(farthest);
        if fits(items, &left, space.room(Side::Left), gap) {
            guests.push(farthest);
        } else {
            left.pop();
        }
    }
    if fit {
        balance(items, [&mut left, &mut right], [space.room(Side::Left), space.room(Side::Right)], gap);
        guests.clear();
    }

    let mut spots = vec![None; items.len()];
    for (side, group) in [(Side::Left, left), (Side::Right, right)] {
        let room = space.room(side);
        let sizes = squeeze(items, &group, room, gap, fit);
        let mut placed = Vec::with_capacity(group.len());
        let mut edge = 0;
        for (&i, &(level, width)) in group.iter().zip(&sizes) {
            let place = items[i].place.filter(|p| p.side == side);
            let distance = match place {
                _ if fit => edge,
                _ if guests.contains(&i) => (room - width).max(edge),
                Some(p) => {
                    // Jarak di sisi kiri dihitung dari tepi taskbar, bukan dari ruang kosongnya.
                    let wanted = if side == Side::Left { p.offset - space.left.0 } else { p.offset };
                    let attached = p.attached.unwrap_or(wanted <= edge + gap + SNAP);
                    if attached { edge } else { wanted.max(edge) }
                }
                None => edge,
            };
            edge = distance;
            if width > 0 {
                edge += width + gap;
                placed.push((i, level, distance, width));
            }
        }
        let mut limit = room;
        for (i, level, distance, width) in placed.into_iter().rev() {
            let distance = distance.min(limit - width);
            limit = distance - gap;
            spots[i] = Some(Spot { side, x: space.x(side, distance, width), width, level });
        }
    }
    spots
}

/// Modul yang letaknya tersimpan di satu sisi, dari ujung barisan.
fn chain(items: &[Item], side: Side) -> Vec<usize> {
    let mut found: Vec<usize> = (0..items.len()).filter(|&i| items[i].place.is_some_and(|p| p.side == side)).collect();
    found.sort_by_key(|&i| items[i].place.map(|p| p.offset));
    found
}

/// Memindahkan modul dari sisi yang sesak ke sisi yang lega, selama ada yang jadi lebih rinci.
fn balance(items: &[Item], sides: [&mut Vec<usize>; 2], rooms: [i32; 2], gap: i32) {
    let cost = |side: &Vec<usize>, room: i32| -> usize { squeeze(items, side, room, gap, false).iter().map(|s| s.0).sum() };
    for _ in 0..items.len() {
        let now = [0, 1].map(|k| cost(sides[k], rooms[k]));
        let best = [(0, 1), (1, 0)].into_iter().filter(|&(from, _)| now[from] > 0).find(|&(from, to)| {
            let (mut source, mut target) = (sides[from].clone(), sides[to].clone());
            target.push(take_last(items, &mut source));
            fits(items, &target, rooms[to], gap) && cost(&source, rooms[from]) + cost(&target, rooms[to]) < now[0] + now[1]
        });
        let Some((from, to)) = best else { return };
        let moved = take_last(items, sides[from]);
        sides[to].push(moved);
    }
}

fn take_last(items: &[Item], group: &mut Vec<usize>) -> usize {
    let last = group.iter().rposition(|&i| !items[i].levels.is_empty()).unwrap();
    group.remove(last)
}

fn fits(items: &[Item], group: &[usize], room: i32, gap: i32) -> bool {
    let widths = group.iter().map(|&i| items[i].least()).filter(|&w| w > 0);
    let used = widths.map(|w| w + gap).sum::<i32>() - gap;
    used <= room.max(-gap)
}

/// Memilih tingkat dan lebar tiap modul supaya semuanya muat di `room`.
///
/// Teks dipersempit dulu. Kalau belum cukup, modul diringkas satu per satu: yang paling rinci
/// lebih dulu, dan sebisa mungkin satu modul yang penghematannya pas.
fn squeeze(items: &[Item], group: &[usize], room: i32, gap: i32, grow: bool) -> Vec<(usize, i32)> {
    let mut levels = vec![0; group.len()];
    let at = |k: usize, level: usize| items[group[k]].levels.get(level).copied().unwrap_or_default();
    // Tingkat berikutnya yang memang lebih sempit.
    let next = |k: usize, level: usize| {
        let count = items[group[k]].levels.len();
        (level + 1..count).find(|&l| at(k, l).readable < at(k, level).readable)
    };
    let shown = group.iter().filter(|&&i| !items[i].levels.is_empty()).count() as i32;
    let used = |levels: &[usize]| (0..group.len()).map(|k| at(k, levels[k]).readable).sum::<i32>() + gap * (shown - 1).max(0);

    let mut over = used(&levels) - room;
    while over > 0 {
        let steps = (0..group.len()).filter_map(|k| {
            let to = next(k, levels[k])?;
            Some((k, to, at(k, levels[k]).readable - at(k, to).readable))
        });
        let rank = |k: usize| (items[group[k]].pinned, levels[k]);
        let detailed = steps.clone().map(|(k, ..)| rank(k)).min();
        let candidates = steps.filter(|(k, ..)| Some(rank(*k)) == detailed);
        let best = candidates.min_by_key(|&(_, _, saved)| if saved >= over { (0, saved) } else { (1, -saved) });
        let Some((k, to, saved)) = best else { break };
        levels[k] = to;
        over -= saved;
    }
    // Ringkasan terakhir bisa menyisakan ruang untuk mengembalikan yang lain.
    for k in 0..group.len() {
        for level in 0..levels[k] {
            let extra = at(k, level).readable - at(k, levels[k]).readable;
            if over + extra <= 0 {
                over += extra;
                levels[k] = level;
                break;
            }
        }
    }
    let twins: Vec<usize> = (0..group.len()).filter(|&k| items[group[k]].twin && !items[group[k]].levels.is_empty()).collect();
    let tightest = twins.iter().map(|&k| levels[k]).max().unwrap_or(0);
    for k in twins {
        let level = tightest.min(items[group[k]].levels.len() - 1);
        if at(k, level).readable < at(k, levels[k]).readable {
            over -= at(k, levels[k]).readable - at(k, level).readable;
            levels[k] = level;
        }
    }
    let mut spare = (-over).max(0);
    let mut sizes: Vec<(usize, i32)> = (0..group.len())
        .map(|k| {
            let Widths { ideal, readable, .. } = at(k, levels[k]);
            let extra = (ideal - readable).min(spare);
            spare -= extra;
            (levels[k], readable + extra)
        })
        .collect();
    if grow {
        // Judul yang terpotong boleh memakai ruang yang masih kosong.
        for (k, size) in sizes.iter_mut().enumerate() {
            let extra = (at(k, size.0).most - size.1).clamp(0, spare);
            spare -= extra;
            size.1 += extra;
        }
    }
    sizes
}

/// Satu modul di barisan baru: indeks, jarak dari ujung, lebar, dan apakah ia menempel.
pub type Link = (usize, i32, i32, bool);

/// Barisan di satu sisi setelah sebuah modul dijatuhkan. `shown` berisi indeks, jarak, dan lebar
/// modul yang terlihat; urutannya mengikuti titik tengah, jadi menjatuhkan modul di atas
/// tetangganya akan menukar keduanya. Modul yang sedang tersembunyi tetap di belakang tetangga
/// lamanya. `None` kalau tidak muat.
pub fn settle(items: &[Item], side: Side, mut shown: Vec<(usize, i32, i32)>, room: i32, gap: i32) -> Option<Vec<Link>> {
    let group: Vec<usize> = shown.iter().map(|s| s.0).collect();
    if !fits(items, &group, room, gap) {
        return None;
    }
    shown.sort_by_key(|&(_, distance, width)| 2 * distance + width);
    let mut edge = 0;
    for (_, distance, width) in &mut shown {
        *distance = (*distance).max(edge);
        edge = *distance + *width + gap;
    }
    let mut limit = room;
    for (_, distance, width) in shown.iter_mut().rev() {
        *distance = (*distance).min(limit - *width).max(0);
        limit = *distance - gap;
    }

    let old = chain(items, side);
    let mut order: Vec<(usize, Option<(i32, i32)>)> = shown.iter().map(|&(i, d, w)| (i, Some((d, w)))).collect();
    for (at, &hidden) in old.iter().enumerate().filter(|(_, i)| items[**i].levels.is_empty()) {
        let before = old[..at].iter().rev().find_map(|i| order.iter().position(|o| o.0 == *i));
        order.insert(before.map_or(0, |b| b + 1), (hidden, None));
    }

    let (mut links, mut edge) = (Vec::with_capacity(order.len()), 0);
    for (k, &(i, seen)) in order.iter().enumerate() {
        match seen {
            Some((distance, width)) => {
                links.push((i, distance, width, distance <= edge + SNAP));
                edge = distance + width + gap;
            }
            // Sedikit di depan modul berikutnya, supaya urutannya tidak seri.
            None => {
                let following = order[k..].iter().take_while(|o| o.1.is_none()).count() as i32;
                links.push((i, edge - following, 0, true));
            }
        }
    }
    Some(links)
}

/// Sisi yang paling dekat dengan titik tengah modul yang baru dijatuhkan.
pub fn nearest_side(space: Space, x: i32, width: i32) -> Side {
    let centre = x + width / 2;
    let distance = |(from, to): (i32, i32)| {
        if to - from < width { i32::MAX } else { (from - centre).max(centre - to).max(0) }
    };
    if distance(space.left) < distance(space.right) { Side::Left } else { Side::Right }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SPACE: Space = Space { left: (0, 600), right: (1200, 1700) };

    fn at(side: Side, offset: i32, attached: bool) -> Option<Position> {
        Some(Position { side, offset, attached: Some(attached) })
    }

    fn levels(widths: &[(i32, i32)], place: Option<Position>) -> Item {
        Item { levels: widths.iter().map(|&(ideal, readable)| Widths { ideal, readable, most: ideal }).collect(), place, twin: false, pinned: false }
    }

    fn fixed(width: i32, place: Option<Position>) -> Item {
        levels(&[(width, width)], place)
    }

    const LOOSE: Rules = Rules { gap: 4, fit: false };
    const FIT: Rules = Rules { gap: 4, fit: true };

    fn xs(items: &[Item], space: Space) -> Vec<Option<(i32, i32)>> {
        arrange(items, space, LOOSE).into_iter().map(|s| s.map(|s| (s.x, s.width))).collect()
    }

    #[test]
    fn unplaced_modules_stack_against_the_tray_in_order() {
        let items = [fixed(50, None), fixed(50, None), fixed(8, at(Side::Left, 8, false))];
        assert_eq!(xs(&items, SPACE), [Some((1596, 50)), Some((1650, 50)), Some((8, 8))]);
    }

    #[test]
    fn placed_modules_keep_their_gap() {
        let items = [fixed(50, at(Side::Right, 200, false)), fixed(50, at(Side::Right, 0, false))];
        assert_eq!(xs(&items, SPACE), [Some((1450, 50)), Some((1650, 50))]);
    }

    #[test]
    fn attached_modules_follow_a_neighbour_that_shrinks_or_hides() {
        let row = |middle| {
            [fixed(50, at(Side::Right, 298, true)), middle, fixed(50, at(Side::Right, 0, true)), fixed(50, at(Side::Right, 400, false))]
        };
        let song = |width| fixed(width, at(Side::Right, 54, true));
        assert_eq!(xs(&row(song(240)), SPACE), [Some((1352, 50)), Some((1406, 240)), Some((1650, 50)), Some((1250, 50))]);
        assert_eq!(xs(&row(song(40)), SPACE), [Some((1552, 50)), Some((1606, 40)), Some((1650, 50)), Some((1250, 50))]);
        let hidden = Item { levels: Vec::new(), place: at(Side::Right, 54, true), twin: false, pinned: false };
        assert_eq!(xs(&row(hidden), SPACE), [Some((1596, 50)), None, Some((1650, 50)), Some((1250, 50))]);
    }

    #[test]
    fn a_growing_module_pushes_instead_of_swapping() {
        let items = [fixed(50, at(Side::Right, 54, false)), fixed(300, at(Side::Right, 0, false))];
        assert_eq!(xs(&items, SPACE), [Some((1346, 50)), Some((1400, 300))]);
    }

    #[test]
    fn old_settings_without_the_flag_attach_when_they_touch() {
        let old = |offset| Some(Position { side: Side::Right, offset, attached: None });
        let items = [fixed(50, old(0)), fixed(50, old(54)), fixed(50, old(200))];
        assert_eq!(xs(&items, SPACE), [Some((1650, 50)), Some((1596, 50)), Some((1450, 50))]);
    }

    #[test]
    fn text_shrinks_then_modules_get_compact_then_the_farthest_goes() {
        let song = levels(&[(240, 150), (150, 100), (40, 40)], None);
        let cpu = levels(&[(100, 100), (60, 60), (30, 30)], None);
        let items = [song, cpu];
        let room = |n| Space { left: (0, 0), right: (0, n) };
        let result = |n| arrange(&items, room(n), LOOSE).into_iter().map(|s| s.map(|s| (s.level, s.width))).collect::<Vec<_>>();
        assert_eq!(result(500), [Some((0, 240)), Some((0, 100))]);
        assert_eq!(result(300), [Some((0, 196)), Some((0, 100))]);
        // Cukup satu modul yang diringkas, yaitu yang hematnya paling pas.
        assert_eq!(result(230), [Some((0, 166)), Some((1, 60))]);
        assert_eq!(result(170), [Some((1, 106)), Some((1, 60))]);
        assert_eq!(result(80), [Some((2, 40)), Some((2, 30))]);
        assert_eq!(result(60), [None, Some((1, 60))]);
        assert_eq!(result(20), [None, None]);
        for n in 0..600 {
            let used: i32 = result(n).iter().flatten().map(|s| s.1 + 4).sum();
            assert!(used - 4 <= n, "{n}");
        }
    }

    #[test]
    fn similar_gauges_get_compact_together() {
        let gauge = || Item { twin: true, ..levels(&[(50, 50), (40, 40), (30, 30)], None) };
        let items = [levels(&[(200, 100)], None), gauge(), gauge()];
        let spots = arrange(&items, Space { left: (0, 0), right: (0, 205) }, LOOSE);
        assert_eq!(spots.iter().flatten().map(|s| (s.level, s.width)).collect::<Vec<_>>(), [(0, 117), (1, 40), (1, 40)]);
    }

    #[test]
    fn fitting_closes_gaps_and_uses_the_roomy_side() {
        let items = [fixed(50, at(Side::Right, 200, false)), fixed(50, at(Side::Right, 0, false)), fixed(30, at(Side::Left, 90, false))];
        let spots = arrange(&items, SPACE, FIT);
        assert_eq!(spots.iter().flatten().map(|s| s.x).collect::<Vec<_>>(), [1596, 1650, 0]);

        // Kanan sesak sampai harus meringkas, padahal kiri kosong.
        let wide = |offset| levels(&[(200, 200), (60, 60)], at(Side::Right, offset, true));
        let items = [wide(0), wide(204), wide(408)];
        let space = Space { left: (0, 400), right: (1000, 1420) };
        let spots = arrange(&items, space, FIT);
        assert_eq!(spots.iter().flatten().map(|s| (s.side, s.level)).collect::<Vec<_>>(), [(Side::Right, 0), (Side::Right, 0), (Side::Left, 0)]);
        // Tanpa ruang di kiri, semuanya tetap di kanan dan tetap tampil.
        let spots = arrange(&items, Space { left: (0, 0), ..space }, FIT);
        assert!(spots.iter().all(|s| s.is_some_and(|s| s.side == Side::Right)));
    }

    #[test]
    fn fitting_lets_long_titles_use_spare_room() {
        let mut song = levels(&[(240, 150)], None);
        song.levels[0].most = 400;
        let width = |n, rules| arrange(&[song.clone(), fixed(100, None)], Space { left: (0, 0), right: (0, n) }, rules)[0].unwrap().width;
        assert_eq!([width(350, FIT), width(450, FIT), width(900, FIT), width(900, LOOSE)], [246, 346, 400, 240]);
    }

    #[test]
    fn chosen_detail_is_kept_until_nothing_else_helps() {
        let two = || levels(&[(100, 100), (40, 40)], None);
        let items = [Item { pinned: true, ..two() }, two()];
        let level = |n| arrange(&items, Space { left: (0, 0), right: (0, n) }, FIT).iter().map(|s| s.unwrap().level).collect::<Vec<_>>();
        assert_eq!([level(204), level(150), level(90)], [vec![0, 0], vec![0, 1], vec![1, 1]]);
    }

    #[test]
    fn overflow_from_the_right_moves_to_the_left_side() {
        let items = [fixed(100, None), fixed(100, None), fixed(80, at(Side::Left, 8, false))];
        let space = Space { left: (0, 300), right: (1000, 1150) };
        assert_eq!(xs(&items, space), [Some((200, 100)), Some((1050, 100)), Some((8, 80))]);
        // Kiri juga penuh, jadi modul itu disembunyikan.
        let space = Space { left: (0, 120), ..space };
        assert_eq!(xs(&items, space), [None, Some((1050, 100)), Some((8, 80))]);
    }

    #[test]
    fn left_modules_move_right_when_there_is_no_left_space() {
        let items = [fixed(100, at(Side::Left, 8, false)), fixed(50, None)];
        let space = Space { left: (0, 0), right: (500, 1700) };
        assert_eq!(xs(&items, space), [Some((1546, 100)), Some((1650, 50))]);
    }

    #[test]
    fn the_left_side_starts_after_the_windows_weather_button() {
        let items = [fixed(100, at(Side::Left, 0, true)), fixed(50, at(Side::Left, 300, false))];
        let space = |from| Space { left: (from, 600), ..SPACE };
        assert_eq!(xs(&items, space(160)), [Some((160, 100)), Some((300, 50))]);
        assert_eq!(xs(&items, space(0)), [Some((0, 100)), Some((300, 50))]);
    }

    #[test]
    fn dropping_past_a_neighbours_centre_swaps_them() {
        let items = [fixed(50, None), fixed(50, None)];
        let drop = |distance| settle(&items, Side::Right, vec![(0, distance, 50), (1, 0, 50)], 500, 4).unwrap();
        assert_eq!(drop(-10), [(0, 0, 50, true), (1, 54, 50, true)]);
        assert_eq!(drop(10), [(1, 0, 50, true), (0, 54, 50, true)]);
        assert_eq!(drop(200), [(1, 0, 50, true), (0, 200, 50, false)]);
        assert_eq!(settle(&items, Side::Right, vec![(0, 0, 50), (1, 0, 50)], 90, 4), None);
    }

    #[test]
    fn hidden_modules_keep_their_place_in_the_row() {
        let hidden = |offset| Item { levels: Vec::new(), place: at(Side::Right, offset, true), twin: false, pinned: false };
        let items = [fixed(50, at(Side::Right, 0, true)), hidden(54), fixed(50, at(Side::Right, 100, true)), hidden(200)];
        let links = settle(&items, Side::Right, vec![(0, 0, 50), (2, 54, 50)], 500, 4).unwrap();
        assert_eq!(links, [(0, 0, 50, true), (1, 53, 0, true), (2, 54, 50, true), (3, 107, 0, true)]);
    }

    #[test]
    fn drop_side_is_the_nearest_one_with_room() {
        assert_eq!(nearest_side(SPACE, 100, 50), Side::Left);
        assert_eq!(nearest_side(SPACE, 700, 50), Side::Left);
        assert_eq!(nearest_side(SPACE, 1100, 50), Side::Right);
        let no_left = Space { left: (0, 0), ..SPACE };
        assert_eq!(nearest_side(no_left, 0, 50), Side::Right);
    }
}
