"""Governed cruise control: the speed limit of the road under the car, and the pedals to hold it.

RoadMap reads the game's own road table (read-only). It is the table traffic takes its
limits from, so a limit here is what an NPC driver at 1.00x aims for. CruiseControl turns
limit and speed into a throttle cap, or into pedals while cruising. Nothing here writes
to the game; the plugin applies the result to the controller input.
"""
import math
import struct

MPH = 2.2369362920544

OFF, LIMITER, CRUISE = 0, 1, 2


class RoadMap:
    """Nearest-road lookup over the loaded parts of the game's road table."""
    STORE_LOAD = 0x2F59D6          # mov rdx, [rip + road store]
    STORE_CODE = "488b15e32e6f0a488b8cca300c0000"
    REGIONS = 0xC30
    GRID_W, GRID_H, CELL = 60, 80, 512.0
    NODE, LINK = 0x34, 16
    FAST_FLAG = 1 << 17            # traffic uses a fixed 70 mph on these
    FAST_LIMIT = 31.2928
    BUCKET = 64.0
    REACH = 22.0                   # metres from the road line that still count as on it
    HEIGHT = 7.0                   # keeps bridges and tunnels apart

    def __init__(self, reader):
        reader.verify(self.STORE_LOAD, self.STORE_CODE)
        self.reader = reader
        self.store_pointer = reader.rip(self.STORE_LOAD, 7, 3)
        self.regions = {}          # region -> [header, nodes, buckets, links]

    def _read(self, address, length):
        return b"".join(self.reader.read(address + at, min(65536, length - at))
                        for at in range(0, length, 65536))

    @classmethod
    def region_at(cls, x, y):
        column, row = math.floor(x / cls.CELL) + 30, math.floor(y / cls.CELL) + 40
        if not (0 <= column < cls.GRID_W and 0 <= row < cls.GRID_H):
            return None
        return row * cls.GRID_W + column

    @classmethod
    def decode_nodes(cls, raw):
        """[(x, y, z, limit in m/s, between)] in table order.

        between names the two junctions an intermediate point lies between; such points
        have no links of their own.
        """
        nodes = []
        for at in range(0, len(raw) - cls.NODE + 1, cls.NODE):
            x, y, z, flags = struct.unpack_from("<3fI", raw, at)
            limit = struct.unpack_from("<e", raw, at + 0x24)[0]
            ends = struct.unpack_from("<2I", raw, at + 0x18)
            nodes.append((x, y, z, cls.FAST_LIMIT if flags & cls.FAST_FLAG else limit,
                          (min(ends), max(ends))))
        return nodes

    def _nodes(self, region):
        """Header and nodes of a loaded region; None when the game has it unloaded."""
        store = self.reader.u64(self.store_pointer)
        address = self.reader.u64(store + self.REGIONS + region * 8) if store else 0
        if not address:
            self.regions.pop(region, None)
            return None
        header = self.reader.read(address, 0x1A)
        known = self.regions.get(region)
        if known and known[0] == header:
            return known
        points, count = struct.unpack_from("<QH", header)
        if not points or not count:
            self.regions.pop(region, None)
            return None
        known = [header, self.decode_nodes(self._read(points, count * self.NODE)), None, {}]
        self.regions[region] = known
        return known

    def _buckets(self, region):
        known = self._nodes(region)
        if not known:
            return {}
        if known[2] is not None:
            return known[2]
        links, count = struct.unpack_from("<QH", known[0], 16)
        buckets, complete, joins = {}, True, {}
        raw = self._read(links, count * self.LINK) if links and count else b""
        linked = set()

        def add(first, second, longest=400):
            if math.dist(first[:2], second[:2]) > longest or first == second:
                return
            joins.setdefault(first, set()).add(second)
            joins.setdefault(second, set()).add(first)
            x0, x1 = sorted((first[0], second[0]))
            y0, y1 = sorted((first[1], second[1]))
            for column in range(int((x0 - self.REACH) // self.BUCKET), int((x1 + self.REACH) // self.BUCKET) + 1):
                for row in range(int((y0 - self.REACH) // self.BUCKET), int((y1 + self.REACH) // self.BUCKET) + 1):
                    buckets.setdefault((column, row), []).append((first, second))

        for at in range(0, len(raw), self.LINK):
            from_region, a, to_region, b = struct.unpack_from("<4H", raw, at)
            if from_region != region or a >= len(known[1]):
                continue
            linked.add(a)
            other = known if to_region == region else (
                self._nodes(to_region) if to_region < self.GRID_W * self.GRID_H else None)
            if not other:
                complete = complete and to_region == region
                continue
            if b >= len(other[1]):
                continue
            add(known[1][a], other[1][b])
        # Intermediate points between the same two junctions follow the road in table order.
        chains = {}
        for index, node in enumerate(known[1]):
            if index not in linked:
                chains.setdefault(node[4], []).append(node)
        for ends, chain in chains.items():
            for before, node in zip(chain, chain[1:]):
                add(before, node, 80)
            junctions = []
            for end in ends:
                place = self._nodes(end & 0xFFFF) if end & 0xFFFF < self.GRID_W * self.GRID_H else None
                if place and end >> 16 < len(place[1]):
                    junctions.append(place[1][end >> 16])
            for node in {chain[0], chain[-1]} if junctions else ():
                add(node, min(junctions, key=lambda other: math.dist(node[:2], other[:2])), 80)
        known[3] = joins
        if complete:               # a missing neighbour may load later: rebuild then
            known[2] = buckets
        return buckets

    def path(self, position, heading, length=160.0):
        """The player's lane ahead: (offset, points), or None away from a road.

        offset is metres left of the road line. points are (x, y, distance along) at that
        same offset, following the straightest way at every junction.
        """
        x, y, z = position
        region = self.region_at(x, y)
        if region is None:
            return None
        best = None
        for first, second in self._buckets(region).get(
                (int(x // self.BUCKET), int(y // self.BUCKET)), ()):
            sx, sy = second[0] - first[0], second[1] - first[1]
            size = math.hypot(sx, sy)
            if size < .5:
                continue
            sx, sy = sx / size, sy / size
            along = (x - first[0]) * sx + (y - first[1]) * sy
            facing = heading[0] * sx + heading[1] * sy
            if not -2 <= along <= size + 2 or abs(facing) < .9 or abs(
                    first[2] + (second[2] - first[2]) * along / size - z) > self.HEIGHT:
                continue
            side = (y - first[1]) * sx - (x - first[0]) * sy
            if facing < 0:
                first, second, side, along = second, first, -side, size - along
            cost = abs(side) + 20 * (1 - abs(facing))
            if abs(side) < self.REACH and (best is None or cost < best[0]):
                best = cost, first, second, side, along
        if best is None:
            return None
        _, first, second, offset, along = best
        line, reach = [first, second], math.dist(first[:2], second[:2]) - along
        while reach < length and len(line) < 80:
            a, b = line[-2:]
            ax, ay, size = b[0] - a[0], b[1] - a[1], math.dist(a[:2], b[:2])
            options = []
            joined = self._joined(b)
            for q in joined if len(joined) > 1 else joined | self._beyond(b):
                step = math.dist(b[:2], q[:2])
                if q in line or step < .5 or abs(q[2] - b[2]) > self.HEIGHT:
                    continue
                turn = (ax * (q[0] - b[0]) + ay * (q[1] - b[1])) / (size * step)
                # Prefer the road that keeps its speed limit when two ways are about as straight.
                options.append((turn - (.03 if abs(q[3] - b[3]) > .1 else 0) - (0 if q in joined else step / 200),
                                turn, q, step))
            if not options or max(options)[1] < .7:
                break
            _, _, q, step = max(options)
            line.append(q)
            reach += step
        points, total = [], -along
        for index, node in enumerate(line):
            before, after = line[max(0, index - 1)], line[min(len(line) - 1, index + 1)]
            dx, dy = after[0] - before[0], after[1] - before[1]
            size = math.hypot(dx, dy) or 1.0
            if index:
                total += math.dist(line[index - 1][:2], node[:2])
            points.append((node[0] - dy / size * offset, node[1] + dx / size * offset, total))
        return offset, points

    def _joined(self, node):
        region = self.region_at(node[0], node[1])
        found = set()
        for place in (region, region and region - 1, region and region + 1,
                      region and region - self.GRID_W, region and region + self.GRID_W):
            known = self.regions.get(place)
            if known:
                found |= known[3].get(node, set())
        return found

    def _beyond(self, node, reach=45.0):
        """Nodes near a loose road end: some pieces of one road are not linked."""
        found = set()
        for dx in (-reach, reach):
            for dy in (-reach, reach):
                known = self.regions.get(self.region_at(node[0] + dx, node[1] + dy))
                for a, b in (known[2] or {}).get((int((node[0] + dx / 2) // self.BUCKET),
                                                  int((node[1] + dy / 2) // self.BUCKET)), ()) if known else ():
                    found |= {q for q in (a, b) if math.dist(q[:2], node[:2]) < reach}
        return found

    def limit(self, position, heading, current=None):
        """Limit in m/s of the road the car is on, or None away from any road.

        heading is the car's (x, y) forward vector. current is the limit in use: it wins
        near-ties so side roads and driveways do not flicker in.
        """
        x, y, z = position
        length = math.hypot(*heading)
        if length < .1 or self.region_at(x, y) is None:
            return None
        hx, hy = heading[0] / length, heading[1] / length
        near = {self.region_at(x + dx, y + dy) for dx in (-60, 60) for dy in (-60, 60)}
        bucket = (int(x // self.BUCKET), int(y // self.BUCKET))
        best = None
        for region in near - {None}:
            for first, second in self._buckets(region).get(bucket, ()):
                sx, sy = second[0] - first[0], second[1] - first[1]
                size = math.hypot(sx, sy)
                if size < .1:
                    continue
                along = min(1.0, max(0.0, ((x - first[0]) * sx + (y - first[1]) * sy) / (size * size)))
                away = math.hypot(first[0] + sx * along - x, first[1] + sy * along - y)
                height = abs(first[2] + (second[2] - first[2]) * along - z)
                if away > self.REACH or height > self.HEIGHT:
                    continue
                value = first[3] if along < .5 else second[3]
                if not 1 < value < 90:
                    continue
                aligned = abs(hx * sx + hy * sy) / size
                cost = away + height + 25 * (1 - aligned)
                if current is not None and abs(value - current) > .1:
                    cost += 3
                if best is None or cost < best[0]:
                    best = cost, value
        return best[1] if best and best[0] < 32 else None


class CruiseControl:
    """Pedals that keep the car at the limit.

    LIMITER caps the driver's own throttle. CRUISE also holds the limit once the driver
    lets go of the throttle, staying behind a slower vehicle ahead; braking or the
    handbrake cancels until the throttle is used.
    """
    KP, KI = .22, .10
    ACCEL, DECEL = 1.5, 2.0        # m/s2 a held speed climbs or falls by itself
    GAS, GAS_RATE = .6, .8         # gentlest full throttle while held, and its rise per second
    BRAKE_MAX = .30
    FOLLOW_BRAKE = .50             # about 7 m/s2; the plugin refuses more
    STOP_GAP, HEADWAY = 4.0, 1.8   # metres and seconds kept behind a lead
    COMFORT = 3.0                  # m/s2 planned for slowing behind a lead
    DROP_BACK = 2.5                # m/s slower than a lead that is too close
    KEEP = 3.0                     # seconds a limit survives without a road
    CONFIRM = .5                   # seconds a new limit must persist
    HANDBRAKE = 0x200              # RB

    def __init__(self):
        self.reset()

    def reset(self):
        self.limit = None
        self.candidate = None
        self.candidate_for = self.lost_for = 0.0
        self.engaged = False
        self.target = None
        self.trim = self.steady = .2   # steady: throttle that last held a speed
        self.sent = 0.0

    def observe_limit(self, limit, elapsed):
        """Feed the road lookup; smooths over junctions and short gaps."""
        if limit is None:
            self.candidate = None
            self.lost_for += elapsed
            if self.lost_for > self.KEEP:
                self.limit = None
                self.engaged = False
            return
        self.lost_for = 0.0
        if self.limit is None or abs(limit - self.limit) < .1:
            self.limit, self.candidate = limit, None
            return
        if self.candidate is None or abs(limit - self.candidate) > .1:
            self.candidate, self.candidate_for = limit, 0.0
        self.candidate_for += elapsed
        if self.candidate_for >= self.CONFIRM:
            self.limit, self.candidate = limit, None

    @classmethod
    def follow_speed(cls, gap, lead_speed):
        """Fastest speed that still closes up on a lead gently."""
        spare = gap - cls.STOP_GAP - cls.HEADWAY * lead_speed
        gain, knee = .6, cls.COMFORT / .36
        if spare > knee:
            return lead_speed + math.sqrt(2 * cls.COMFORT * (spare - knee / 2))
        return max(0.0, lead_speed + (gain * spare if spare > 0 else max(-cls.DROP_BACK, .35 * spare)))

    def update(self, mode, speed, throttle, brake, buttons, elapsed, hold_allowed=True, lead=None):
        """(kind, throttle, brake). kind 0: pedals untouched, 1: throttle is a cap,
        2: throttle and brake are held for the driver. speed is forward, in m/s.
        lead is (gap, speed) of a vehicle to stay behind; it only matters while held."""
        values = (speed, throttle, brake) + tuple(lead or ())
        if (mode not in (LIMITER, CRUISE) or self.limit is None or not 0 < elapsed <= .2 or
                not all(math.isfinite(value) for value in values)):
            self.engaged, self.target = False, None
            return 0, 1.0, 0.0
        follow = self.follow_speed(*lead) if lead else math.inf
        # Deceleration that ends 2.5 m short of touching the lead.
        needed = ((speed - lead[1]) ** 2 / (2 * max(.5, lead[0] - 2.5))
                  if lead and speed > lead[1] else 0.0)
        crawling = speed < min(3.5, self.limit * .4)
        if (mode != CRUISE or not hold_allowed or brake > .05 or buttons & self.HANDBRAKE or
                speed < -1 or (crawling and not (self.engaged and lead))):
            self.engaged = False
        elif throttle > .1 and speed > min(6.7, self.limit * .6):
            self.engaged = True
        if (speed < 0 and not self.engaged) or brake > .05:
            self.target = None
            return 0, 1.0, 0.0
        driving = throttle > .1 or not self.engaged
        if driving:
            self.target, self.sent = None, throttle
            goal = self.limit
        else:
            if self.target is None:
                self.target = speed
            ahead = min(self.limit, follow) - self.target
            if ahead > 0:
                self.target += min(ahead, min(self.ACCEL, .25 + .4 * ahead) * elapsed)
            else:
                # Ease off; only a lead that really needs it is braked for harder.
                rate = max(self.COMFORT if follow < self.limit else self.DECEL, 1.5 * needed + 1)
                self.target += max(ahead, -rate * elapsed)
            # Do not let the goal run away from a car that cannot follow it.
            self.target = max(0.0, speed - 4, min(speed + 4, self.target))
            goal = self.target
        error = goal - speed
        wanted = self.KP * error + self.trim
        limited_by_driver = driving and throttle < wanted
        # Throttle that is already capped must not keep winding the trim up.
        capped = limited_by_driver or (not driving and wanted > self.GAS)
        if error < 0 and not driving:
            self.trim += self.KI * error * elapsed * (4 if error < -1 and self.trim > self.steady else 1)
        elif abs(error) < 2.5 and not (capped and error > 0):
            self.trim += self.KI * error * elapsed * (5 if error > 0 and self.trim < self.steady - .05 else 1)
        # Below zero the trim is a light brake for downhills; only a held cruise brakes.
        self.trim = max(0.0 if driving else -self.BRAKE_MAX, min(1.0, self.trim))
        command = self.KP * error + self.trim
        output = max(0.0, min(1.0, command))
        if driving:
            return 1, output, 0.0
        if speed < .7 and follow < 1:
            # Standing behind the lead: the brake pedal would select reverse.
            self.target, self.trim, self.sent = speed, .1, 0.0
            return 2, 0.0, 0.0
        gas = output if error > 2 else min(output, self.GAS)
        self.sent = gas = min(gas, self.sent + self.GAS_RATE * elapsed)
        if abs(error) < .4 and gas > .02:
            self.steady += (gas - self.steady) * min(1.0, elapsed / 3)
        stop = max(0.0, min(self.BRAKE_MAX, .4 * (-command - .04)))
        if needed > 1.5:
            gas, stop = 0.0, max(stop, min(self.FOLLOW_BRAKE, needed / 12))
        return 2, gas, 0.0 if speed < .7 else stop


class GearChooser:
    """Lowest gear the gearbox should allow while cruising, so it settles in a tall gear.

    The game's automatic only shifts up near the redline. Returns 0 to leave it alone.
    """
    UP, DOWN = .42, .31            # share of maximum revs wanted after a shift, and kept
    PAUSE = .8                     # seconds between shifts

    def __init__(self):
        self.reset()

    def reset(self):
        self.gear, self.next, self.working, self.eased = 0, 0.0, 0.0, True

    def update(self, held, gear, top, ratios, revs, throttle, tick, elapsed):
        if not held or not 1 <= gear <= top < len(ratios) or not 0 < revs < 1.2:
            self.reset()
            return 0
        self.working = self.working + elapsed if throttle > .5 else 0.0
        if tick < self.next:
            return self.gear
        wanted = self.gear
        # After dropping a gear for power, stay there until the car needs much less.
        self.eased = self.eased or throttle < .3
        if revs < self.DOWN or (self.working > .5 and revs < .45):
            wanted = max(0, gear - 1)
            wait = 1.5 if self.working > .5 else self.PAUSE
            self.eased = self.working <= .5
        elif (gear < top and throttle < (.8 if revs > .62 else .5) and
              (self.eased or revs > .62) and ratios[gear] > 0 and
              revs * ratios[gear + 1] / ratios[gear] > self.UP):
            wanted, wait = gear + 1, self.PAUSE
        if wanted != self.gear:
            self.gear, self.next, self.working = wanted, tick + wait, 0.0
        return self.gear


def gearbox(reader, vehicle_handle):
    """(gear, top gear, ratios) with gear 0 as reverse, or None for an unknown layout."""
    component = reader.vehicle_component(vehicle_handle, 16)
    if not component or component[1] != 0x108:
        return None
    raw = reader.read(component[0], 0x108)
    gear, count, top = (struct.unpack_from("<i", raw, at)[0] for at in (0xD4, 0xE4, 0xE8))
    if not 1 < count <= 16 or not 0 < top < count:
        return None
    ratios = reader.read(struct.unpack_from("<Q", raw, 0x38)[0], count * 4)
    return gear, top, struct.unpack("<%df" % count, ratios)


class AutodriveWatch:
    """Notices the game driving the player's car (its autodrive).

    The game's driving routines store their target speed on the vehicle; it stays put
    while the player drives. Pedals held during autodrive would count as the player
    taking over, so cruise must not hold any until the player uses a pedal again.
    """
    def __init__(self):
        self.vehicle = self.target = None
        self.active = False

    def update(self, vehicle_handle, target, throttle, brake):
        changed = self.vehicle == vehicle_handle and target != self.target
        if self.vehicle != vehicle_handle or throttle > .1 or brake > .05:
            self.active = False
        if changed:
            self.active = True
        self.vehicle, self.target = vehicle_handle, target
        return self.active


def ai_target_speed(reader, vehicle_handle):
    """Raw bytes of the target speed last stored by the game's driving routines."""
    base = reader.base
    width = reader.u32(base + 0xABBDFE4)
    index = reader.u16(reader.u64(base + 0xABBDFF0) +
                       2 * ((vehicle_handle & 0x1FFFF) * width + 0x11))
    if index == 0xFFFF:
        return None
    arrays = reader.u64(base + 0xABBE000)
    component = reader.u64(arrays + 0x110) + index * reader.u64(arrays + 0x118)
    return reader.read(component + 0x10B0, 4)
