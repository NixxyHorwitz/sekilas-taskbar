//! Menghubungkan setelan letak dengan hitungan di [`layout`]. Dipakai oleh taskbar asli
//! dan oleh peta taskbar di jendela pengaturan, supaya keduanya selalu sepakat.

use crate::config::{Config, DRAWER, Position, Side};
use crate::layout::{self, Item, Space, Spot};
use crate::modules::stats::GAUGES;
use crate::render::Widths;

pub struct Lineup<'a> {
    pub ids: &'a [&'static str],
    /// Lebar tiap tingkat tampilan per modul, dengan indeks yang sama dengan `ids`. Kosong
    /// berarti modulnya sedang tidak tampil di taskbar.
    pub widths: &'a [Vec<Widths>],
    pub space: Space,
    /// Piksel layar per piksel pada skala 100%.
    pub scale: f32,
}

impl Lineup<'_> {
    fn px(&self, value: i32) -> i32 {
        (value as f32 * self.scale).round() as i32
    }

    /// Indeks modul dan datanya. Urutan di konfigurasi menentukan urutan modul yang belum
    /// pernah digeser; yang tidak tampil tetap ikut supaya tetangganya tahu tempatnya.
    fn items(&self, cfg: &Config) -> (Vec<usize>, Vec<Item>) {
        let known = cfg.modules.iter().filter_map(|id| self.ids.iter().position(|known| known == id));
        let mut order: Vec<usize> = known.collect();
        order.extend((0..self.ids.len()).filter(|&i| !cfg.shows(self.ids[i])));
        let items = order.iter().map(|&i| {
            let place = cfg.positions.get(self.ids[i]).map(|p| Position { offset: self.px(p.offset), ..*p });
            Item { levels: self.widths[i].clone(), place, twin: GAUGES.contains(&self.ids[i]) }
        });
        let items = items.collect();
        (order, items)
    }

    /// Letak semua modul, dengan indeks yang sama dengan `ids`.
    pub fn arrange(&self, cfg: &Config) -> Vec<Option<Spot>> {
        let (order, items) = self.items(cfg);
        let mut spots = vec![None; self.ids.len()];
        for (&i, spot) in order.iter().zip(layout::arrange(&items, self.space, self.px(cfg.gap))) {
            spots[i] = spot;
        }
        spots
    }

    /// Laci yang sedang ditindih modul yang digeser.
    pub fn over_drawer(&self, spots: &[Option<Spot>], index: usize) -> Option<usize> {
        let drawer = self.ids.iter().position(|&id| id == DRAWER).filter(|&d| d != index)?;
        let (moved, target) = (spots[index]?, spots[drawer]?);
        let centre = moved.x + moved.width / 2;
        (target.x..target.x + target.width).contains(&centre).then_some(drawer)
    }

    /// Menyimpan letak baru modul yang digeser, atau memasukkannya ke laci. Modul lain dikunci
    /// di tempat yang sedang terlihat, kecuali tetangga yang terdorong olehnya.
    pub fn drop_at(&self, cfg: &mut Config, spots: &[Option<Spot>], index: usize) {
        let Some(dropped) = spots[index] else { return };
        if self.over_drawer(spots, index).is_some() {
            cfg.set_in_drawer(self.ids[index], true);
            return;
        }
        let target = layout::nearest_side(self.space, dropped.x, dropped.width);
        let (order, items) = self.items(cfg);
        let mut saved = Vec::new();
        for (side, room) in [(Side::Left, self.space.left), (Side::Right, self.space.right)] {
            let shown = order.iter().enumerate().filter_map(|(k, &i)| {
                let spot = spots[i]?;
                let here = if i == index { target } else { spot.side };
                (here == side).then(|| (k, self.space.flip(side, spot.x, spot.width), spot.width))
            });
            let links = layout::settle(&items, side, shown.collect(), room.1 - room.0, self.px(cfg.gap));
            // Kalau sisi tujuannya penuh, seretan dibatalkan daripada menyingkirkan modul lain.
            let Some(links) = links else { return };
            for (k, distance, _, attached) in links {
                let offset = if side == Side::Left { distance + self.space.left.0 } else { distance };
                let offset = (offset as f32 / self.scale).round() as i32;
                saved.push((self.ids[order[k]], Position { side, offset, attached: Some(attached) }));
            }
        }
        cfg.positions.extend(saved.into_iter().map(|(id, position)| (id.to_string(), position)));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn wide(n: i32) -> Vec<Widths> {
        vec![Widths { ideal: n, readable: n }]
    }

    fn config(ids: &[&str]) -> Config {
        Config { modules: ids.iter().map(|id| id.to_string()).collect(), positions: Default::default(), ..Config::default() }
    }

    #[test]
    fn dropping_swaps_neighbours_and_pins_the_rest() {
        let ids = ["cpu", "ram", "gpu"];
        let mut cfg = config(&ids);
        let widths = [wide(50), wide(50), wide(50)];
        let space = Space { left: (0, 100), right: (500, 1000) };
        let line = Lineup { ids: &ids, widths: &widths, space, scale: 1.0 };
        let mut spots = line.arrange(&cfg);
        assert_eq!(spots.iter().map(|s| s.unwrap().x).collect::<Vec<_>>(), [842, 896, 950]);

        spots[0].as_mut().unwrap().x = 905;
        line.drop_at(&mut cfg, &spots, 0);
        let after = line.arrange(&cfg);
        assert!(after[1].unwrap().x < after[0].unwrap().x && after[0].unwrap().x < after[2].unwrap().x);
        assert_eq!(cfg.positions["gpu"].offset, 0);
    }

    #[test]
    fn dropping_on_a_full_side_changes_nothing() {
        let ids = ["cpu", "ram"];
        let mut cfg = config(&ids);
        cfg.positions = [("cpu".into(), Position { side: Side::Left, offset: 0, attached: None })].into();
        let widths = [wide(90), wide(60)];
        let line = Lineup { ids: &ids, widths: &widths, space: Space { left: (0, 100), right: (500, 600) }, scale: 1.0 };
        let mut spots = line.arrange(&cfg);
        let before = cfg.clone();
        spots[0] = Some(Spot { side: Side::Right, x: 505, width: 90, level: 0 });
        line.drop_at(&mut cfg, &spots, 0);
        assert_eq!(cfg, before);
    }

    #[test]
    fn dropping_on_the_drawer_puts_the_module_inside() {
        let ids = [DRAWER, "cpu", "ram"];
        let mut cfg = config(&ids);
        let widths = [wide(40), wide(50), wide(50)];
        let line = Lineup { ids: &ids, widths: &widths, space: Space { left: (0, 100), right: (500, 1000) }, scale: 1.0 };
        let mut spots = line.arrange(&cfg);
        spots[2].as_mut().unwrap().x = spots[0].unwrap().x;
        line.drop_at(&mut cfg, &spots, 2);
        assert!(cfg.in_drawer("ram") && cfg.on_bar("cpu"));
        assert!(cfg.positions.is_empty());
    }
}
