//! The game's road table, read only (0.23.0; DriveLab 0.6.3's `RoadMap`, MIT): the table traffic takes its speed
//! limits from. Regions of 512 m on a 60 x 80 grid; each loaded region has its nodes (position, flags, limit as a
//! half float) and links. The store is found through the code that loads it, checked byte for byte.

use std::collections::HashMap;

use super::image::safe_read;
use super::log;
use crate::cruise::{self, Node};

/// `mov rdx, [rip + road store]; mov rcx, [rdx + rcx*8 + 0xC30]` (DriveLab's check).
const STORE_LOAD: usize = 0x2F_59D6;
const STORE_CODE: [u8; 15] = [0x48, 0x8b, 0x15, 0xe3, 0x2e, 0x6f, 0x0a, 0x48, 0x8b, 0x8c, 0xca, 0x30, 0x0c, 0x00, 0x00];
const REGIONS: usize = 0xC30;

fn u64_at(at: usize) -> Option<u64> {
    let mut b = [0u8; 8];
    safe_read(at, &mut b).then(|| u64::from_le_bytes(b))
}

fn read(at: usize, len: usize) -> Option<Vec<u8>> {
    let mut out = vec![0u8; len];
    for chunk in (0..len).step_by(65536) {
        let end = (chunk + 65536).min(len);
        if !safe_read(at + chunk, &mut out[chunk..end]) {
            return None;
        }
    }
    Some(out)
}

struct Region {
    header: [u8; 0x1A],
    nodes: Vec<Node>,
    pieces: Option<Vec<(Node, Node)>>,
}

pub struct Roads {
    store_pointer: usize,
    regions: HashMap<i32, Region>,
}

impl Roads {
    /// The table's store, if the game's code that loads it is as expected.
    pub fn find(base: usize) -> Option<Roads> {
        let mut code = [0u8; 15];
        if !safe_read(base + STORE_LOAD, &mut code) || code != STORE_CODE {
            log::line(format!("speed limits: the road table's code is not as expected ({code:02x?}); limiter and cruise off"));
            return None;
        }
        let disp = i32::from_le_bytes([code[3], code[4], code[5], code[6]]);
        let store_pointer = (base + STORE_LOAD + 7) as i64 + i64::from(disp);
        Some(Roads { store_pointer: store_pointer as usize, regions: HashMap::new() })
    }

    /// Header and nodes of a loaded region; None when the game has it unloaded.
    fn load(&mut self, region: i32) -> bool {
        let Some(store) = u64_at(self.store_pointer).filter(|&s| s != 0) else { return false };
        let Some(address) = u64_at(store as usize + REGIONS + region as usize * 8).filter(|&a| a != 0) else {
            self.regions.remove(&region);
            return false;
        };
        let Some(h) = read(address as usize, 0x1A) else { return false };
        let mut header = [0u8; 0x1A];
        header.copy_from_slice(&h);
        if self.regions.get(&region).is_some_and(|r| r.header == header) {
            return true;
        }
        let points = u64::from_le_bytes(header[0..8].try_into().unwrap_or_default());
        let count = u16::from_le_bytes([header[8], header[9]]) as usize;
        if points == 0 || count == 0 {
            self.regions.remove(&region);
            return false;
        }
        let Some(raw) = read(points as usize, count * cruise::NODE) else { return false };
        self.regions.insert(region, Region { header, nodes: cruise::decode_nodes(&raw), pieces: None });
        true
    }

    fn pieces(&mut self, region: i32) -> Option<Vec<(Node, Node)>> {
        if !self.load(region) {
            return None;
        }
        if let Some(p) = self.regions.get(&region).and_then(|r| r.pieces.clone()) {
            return Some(p);
        }
        let header = self.regions.get(&region)?.header;
        let links_at = u64::from_le_bytes(header[16..24].try_into().unwrap_or_default());
        let count = u16::from_le_bytes([header[24], header[25]]) as usize;
        let raw = if links_at != 0 && count != 0 { read(links_at as usize, count * cruise::LINK).unwrap_or_default() } else { Vec::new() };
        let links = cruise::decode_links(&raw);
        // the regions these links reach, loaded first
        let others: Vec<i32> = links.iter().map(|l| i32::from(l.2)).filter(|&r| r != region && r < cruise::GRID_W * cruise::GRID_H).collect();
        let mut more: Vec<i32> = others.clone();
        for n in &self.regions.get(&region)?.nodes {
            for end in [n.ends.0, n.ends.1] {
                let r = (end & 0xFFFF) as i32;
                if n.ends != (0, 0) && r != region && r < cruise::GRID_W * cruise::GRID_H {
                    more.push(r);
                }
            }
        }
        more.sort_unstable();
        more.dedup();
        for r in &more {
            self.load(*r);
        }
        let regions = &self.regions;
        let nodes_of = |r: i32| regions.get(&r).map(|x| x.nodes.as_slice());
        let (pieces, complete) = cruise::segments(region, &regions.get(&region)?.nodes, &links, &nodes_of);
        if complete {
            // a missing neighbour may load later: build again then
            if let Some(r) = self.regions.get_mut(&region) {
                r.pieces = Some(pieces.clone());
            }
        }
        Some(pieces)
    }

    /// The road pieces of the regions within `reach` metres of a point.
    fn near(&mut self, x: f32, y: f32, reach: f32) -> Vec<Vec<(Node, Node)>> {
        let mut near: Vec<i32> = [(-reach, -reach), (-reach, reach), (reach, -reach), (reach, reach), (0.0, 0.0)].iter().filter_map(|(dx, dy)| cruise::region_at(x + dx, y + dy)).collect();
        near.sort_unstable();
        near.dedup();
        near.iter().filter_map(|&r| self.pieces(r)).collect()
    }

    /// The limit (m/s) of the road under the car, or None away from any road.
    pub fn limit(&mut self, position: (f32, f32, f32), heading: (f32, f32), current: Option<f32>) -> Option<f32> {
        cruise::region_at(position.0, position.1)?;
        let lists = self.near(position.0, position.1, 60.0);
        let refs: Vec<&[(Node, Node)]> = lists.iter().map(|l| l.as_slice()).collect();
        cruise::limit_at(&refs, position, heading, current)
    }

    /// The player's lane ahead (160 m), for finding the car to follow round bends.
    pub fn lane(&mut self, position: (f32, f32, f32), heading: (f32, f32)) -> Option<crate::lead::Lane> {
        cruise::region_at(position.0, position.1)?;
        let lists = self.near(position.0, position.1, 170.0);
        let refs: Vec<&[(Node, Node)]> = lists.iter().map(|l| l.as_slice()).collect();
        cruise::lane_path(&refs, position, heading, 160.0)
    }
}

/// The player's car: world position (DriveLab's decode: xyz offsets plus signed 32 m cells) and forward (x, y).
pub fn car_pose(ent: usize) -> Option<((f32, f32, f32), (f32, f32))> {
    if ent == 0 {
        return None;
    }
    let raw = read(ent, 0xA0)?;
    if raw[0x30] != 2 {
        return None;
    }
    let f = |at: usize| f32::from_le_bytes(raw[at..at + 4].try_into().unwrap_or_default());
    let cell = |at: usize| f32::from(i16::from_le_bytes([raw[at], raw[at + 1]]));
    let pos = (f(0x70) + cell(0x7C) * 32.0, f(0x74) + cell(0x7E) * 32.0, f(0x78));
    let fwd = (f(0x50), f(0x54));
    [pos.0, pos.1, pos.2, fwd.0, fwd.1].iter().all(|v| v.is_finite()).then_some((pos, fwd))
}
