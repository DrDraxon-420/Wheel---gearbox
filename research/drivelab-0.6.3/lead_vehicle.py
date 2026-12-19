"""Finds the vehicle ahead in the player's own path, for cruise control. Read-only."""
import collections
import json
import math
import struct

from gauge_telemetry import decode_world_position


class Traffic:
    """Nearby vehicles with position, heading, velocity and box, from the game's tables."""
    VEHICLES = 0x40000
    PHYSICAL = 0x66                # descriptor field naming the physical component slot
    RANGE = 220.0
    REFRESH = .25                  # seconds between full listings

    def __init__(self, reader):
        self.reader = reader
        self.near = []             # (index, record address)
        self.next = 0.0
        self.boxes = {}            # model info -> (min xyz, max xyz)

    def _listing(self):
        read = self.reader
        descriptor, width = read.descriptor(self.VEHICLES)
        capacity = read.u32(descriptor + 0x10)
        slot = read.u8(descriptor + self.PHYSICAL)
        if slot >= width:
            return []
        mapping, size = read.u64(descriptor + 0x20), capacity * width * 2
        raw = b"".join(read.read(mapping + at, min(65536, size - at))
                       for at in range(0, size, 65536))
        array, stride = struct.unpack("<QQ", read.read(read.u64(descriptor + 0x30) + slot * 16, 16))
        if not array or not 0x90 <= stride <= 0x100000:
            return []
        result = []
        for index in range(capacity):
            place = struct.unpack_from("<H", raw, (index * width + slot) * 2)[0]
            if place != 0xFFFF:
                result.append((index, array + place * stride))
        return result

    def _box(self, model):
        box = self.boxes.get(model)
        if box is None:
            raw = self.reader.read(model + 0x30, 0x1C)
            low, high = struct.unpack_from("<3f", raw), struct.unpack_from("<3f", raw, 16)
            if not all(math.isfinite(v) for v in low + high) or not all(
                    .2 < b - a < 40 for a, b in zip(low, high)):
                return None
            box = self.boxes[model] = low, high
        return box

    def vehicle(self, index, record):
        """(index, position, heading xy, velocity, box) or None."""
        head = self.reader.read(record, 0x8C)
        entity = struct.unpack_from("<Q", head, 8)[0] & ~15
        if not entity:
            return None
        raw = self.reader.read(entity, 0xA0)
        if raw[0x30] != 2 or struct.unpack_from("<I", raw, 0x9C)[0] & 0x1FFFF != index:
            return None
        position = decode_world_position(raw[0x70:0x80])
        forward = struct.unpack_from("<2f", raw, 0x50)
        velocity = struct.unpack_from("<3f", head, 0x80)
        box = self._box(struct.unpack_from("<Q", raw, 0x20)[0])
        size = math.hypot(*forward)
        if box is None or not all(map(math.isfinite, position + velocity)) or size < .3:
            return None
        return index, position, (forward[0] / size, forward[1] / size), velocity, box

    def around(self, position, tick):
        """Vehicles within RANGE, skipping any that vanish while being read."""
        full = tick >= self.next
        if full:
            self.near, self.next = self._listing(), tick + self.REFRESH
        found, kept = [], []
        for entry in self.near:
            try:
                vehicle = self.vehicle(*entry)
            except (OSError, RuntimeError, ValueError, struct.error):
                continue
            if vehicle and math.dist(vehicle[1], position) < self.RANGE:
                found.append(vehicle)
                kept.append(entry)
        self.near = kept
        return found


class LeadFinder:
    """Picks the vehicle to follow: (gap in metres, speed along the path in m/s)."""
    CONFIRM = .15                  # seconds a new lead must persist
    CONFIRM_FAR = .35              # the same beyond 25 m, where the lane is less certain
    FAR_ASIDE = 1.6                # metres off our line still taken as our lane beyond 25 m
    KEEP = 1.0                     # seconds a lead survives a missed detection
    HOLD_ASIDE = .7                # extra metres off our line a followed car may stray

    def __init__(self):
        self.reset()

    def reset(self):
        self.lead = None
        self.index = self.waiting = None
        self.since = self.seen = self.updated = 0.0
        self.headings = []
        self.leaving = set()

    def _curvature(self, heading, speed, tick):
        self.headings = [h for h in self.headings if tick - h[0] < .35] + [(tick, heading)]
        then, before = self.headings[0]
        if tick - then < .1 or speed < 3:
            return 0.0
        turn = math.atan2(before[0] * heading[1] - before[1] * heading[0],
                          before[0] * heading[0] + before[1] * heading[1])
        return max(-.08, min(.08, turn / (tick - then) / speed))

    @staticmethod
    def _along(points, position):
        """(distance along, distance aside, direction, side) on the lane ahead; side 1 is right."""
        best = None
        for a, b in zip(points, points[1:]):
            sx, sy = b[0] - a[0], b[1] - a[1]
            size = math.hypot(sx, sy)
            if size < .01:
                continue
            t = min(1.0, max(0.0, ((position[0] - a[0]) * sx + (position[1] - a[1]) * sy) / size ** 2))
            ex, ey = position[0] - a[0] - sx * t, position[1] - a[1] - sy * t
            aside = math.hypot(ex, ey)
            if best is None or aside < best[1]:
                best = a[2] + (b[2] - a[2]) * t, aside, (sx / size, sy / size), 1 if ex * sy > ey * sx else -1
        return best

    def candidates(self, own, vehicles, lane, curvature):
        self.leaving = set()
        _, position, heading, _, box = own
        half, nose = (box[1][0] - box[0][0]) / 2, box[1][1]
        for index, other, facing, velocity, size in vehicles:
            dx, dy = other[0] - position[0], other[1] - position[1]
            ahead = dx * heading[0] + dy * heading[1]
            if index == own[0] or ahead < 1 or abs(other[2] - position[2]) > 4 + ahead * .12:
                continue
            right = dx * heading[1] - dy * heading[0] + curvature * ahead * ahead / 2
            aside, side = abs(right), 1 if right > 0 else -1
            followed = index == self.index and self.lead is not None
            distance, way = ahead, heading
            place = self._along(lane[1], other) if lane else None
            near = aside
            # Straight ahead and pointing our way: believable without (or against) the road data.
            aligned = near < (2.2 if followed else 1.3) and ahead < (90 if followed else 70) and facing[0] * heading[0] + facing[1] * heading[1] > .985
            if place and place[0] > 0 and ahead >= 18:
                distance, aside, way, side = place
                if near < aside and (aligned and aside < 4 or ahead < 30 and near < 1.5 and aside < 2.5):
                    aside, side = near, 1 if right > 0 else -1
            elif ahead > 40 and not aligned:
                continue
            cosine = abs(facing[0] * way[0] + facing[1] * way[1])
            sine = math.sqrt(max(0.0, 1 - cosine * cosine))
            length, width = size[1][1] - size[0][1], size[1][0] - size[0][0]
            reach = half + (sine * length + cosine * width) / 2 - .2
            if sine > .5 and aside > 2.4:
                reach -= .4                # turned in the next lane: only its tail is near ours
            limit = min(reach, self.FAR_ASIDE) if distance > 25 else reach
            if aside > limit + (self.HOLD_ASIDE if followed else 0):
                continue
            speed = velocity[0] * way[0] + velocity[1] * way[1]
            across = abs(velocity[0] * way[1] - velocity[1] * way[0])
            gap = max(0.0, distance - nose - (cosine * length + sine * width) / 2)
            # Turning off or changing lane: clear of us by the time we get there.
            outward = (velocity[0] * way[1] - velocity[1] * way[0]) * side
            closing = own[3][0] * heading[0] + own[3][1] * heading[1] - speed
            if outward > .5 and aside > 1.2 and (
                    aside + outward * min(3.0, gap / max(1.0, closing)) > reach + .3):
                self.leaving.add(index)
                continue
            # Oncoming cars (also standing ones), and cars just crossing well ahead, are not followed.
            facing_us = facing[0] * way[0] + facing[1] * way[1] < -.5
            if speed < -2 or (gap > 12 and facing_us) or (across > 3 and gap > 25):
                continue
            yield gap, max(0.0, speed), index

    def update(self, own, vehicles, lane, speed, tick):
        curvature = self._curvature(own[2], speed, tick)
        best = min(self.candidates(own, vehicles, lane, curvature), default=None)
        recent = (self.lead is not None and tick - self.seen <= self.KEEP and
                  self.index not in self.leaving)
        if recent and best is None or recent and best[2] != self.index:
            # Not seen just now: assume it carries on at the same speed.
            step = max(0.0, min(.2, tick - self.updated))
            self.lead = max(0.0, self.lead[0] - (speed - self.lead[1]) * step), self.lead[1]
        self.updated = tick
        if best is None:
            self.waiting = None
            if not recent:
                self.lead = self.index = None
            return self.lead
        if best[2] != self.index:
            # Keep the old lead until the new one has proved itself.
            if self.waiting != best[2]:
                self.waiting, self.since = best[2], tick
            if tick - self.since < (self.CONFIRM_FAR if best[0] > 25 else self.CONFIRM):
                if not recent:
                    self.lead = self.index = None
                return self.lead
            self.index = best[2]
        self.waiting, self.seen, self.lead = None, tick, best[:2]
        return self.lead


class BlackBox:
    """Keeps the last seconds of cruising and saves them when something looks wrong."""
    SECONDS, AFTER, SLOTS = 20.0, 3.0, 12

    def __init__(self, folder):
        self.folder, self.slot = folder, 0
        self.frames = collections.deque()
        self.next = self.quiet = 0.0
        self.reason = self.due = None
        self.held, self.lead = False, None

    def note(self, tick, own, vehicles, lane, lead, index, result, pedals, engaged):
        reason = None
        speed = math.hypot(*own[3][:2])
        if self.held and (pedals[0] > .1 or pedals[1] > .05):
            reason = "driver took over"
        elif result[0] == 2 and result[2] >= .2:
            reason = "braked"
        elif engaged and speed > 8 and lead and lead[0] < 15 and not self.lead:
            reason = "car seen late"
        elif engaged and speed > 8 and self.lead and not lead and self.lead[0] < 40:
            reason = "car lost"
        self.held, self.lead = result[0] == 2, lead
        if reason and not self.reason and tick >= self.quiet:
            self.reason, self.due = reason, tick + self.AFTER
        if tick >= self.next:
            self.next = tick + .1
            x, y = own[1][:2]
            near = [(v[0], [round(p, 2) for p in v[1]], [round(p, 3) for p in v[2]],
                     [round(p, 2) for p in v[3]], [[round(p, 2) for p in corner] for corner in v[4]])
                    for v in vehicles if abs(v[1][0] - x) < 130 and abs(v[1][1] - y) < 130]
            self.frames.append((round(tick, 2), own[0], near,
                                lane and (round(lane[0], 2), [[round(p, 1) for p in q] for q in lane[1]]),
                                lead, index, result, pedals))
            while self.frames and tick - self.frames[0][0] > self.SECONDS:
                self.frames.popleft()
        if self.reason and tick >= self.due:
            path = self.folder / ("cruise-trace-%02d.json" % self.slot)
            saved, self.slot = self.reason, (self.slot + 1) % self.SLOTS
            self.reason, self.quiet = None, tick + 8
            try:
                path.write_text(json.dumps({"reason": saved, "frames": list(self.frames)},
                                           separators=(",", ":")), encoding="ascii")
            except OSError:
                return None
            return "%s, saved %s" % (saved, path.name)
        return None
