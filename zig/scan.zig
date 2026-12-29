//! Finds tag boundaries and the byte ranges the parser never needs to see: comments and the bodies of
//! `<script>` and `<style>`.
//!
//! This is the same scan as `crates/aether-core/src/prescan.rs`, which explains the rules. Tests in the
//! crate hold the two to identical output.

const std = @import("std");

/// Bounds stay checked in the release build. A failed check stops the process without the printing code.
pub const panic = std.debug.no_panic;

const Kind = enum(u32) { open = 0, close = 1, comment = 2, raw = 3 };

const Span = extern struct { start: u32, end: u32, kind: Kind };

/// Counts every span and stores those that fit.
const Sink = struct {
    out: []Span,
    count: usize = 0,

    fn push(self: *Sink, start: usize, end: usize, kind: Kind) void {
        if (self.count < self.out.len) {
            self.out[self.count] = .{ .start = @intCast(start), .end = @intCast(end), .kind = kind };
        }
        self.count += 1;
    }
};

/// Writes at most `cap` spans to `out` and returns how many there are in total. The caller asks again
/// with more room when the result is larger than `cap`. `len` must fit 32 bits.
export fn aether_scan(html: [*]const u8, len: usize, out: [*]Span, cap: usize) usize {
    var sink: Sink = .{ .out = out[0..cap] };
    scan(html[0..len], &sink);
    return sink.count;
}

fn scan(b: []const u8, spans: *Sink) void {
    var foreign: usize = 0;
    var i: usize = 0;
    while (find(b, i, '<')) |lt| {
        const next = at(b, lt + 1);
        if (std.ascii.isAlphabetic(next)) {
            const end = tagEnd(b, lt + 1);
            spans.push(lt, end, .open);
            i = end;
            const name = tagName(b[lt + 1 .. end]);
            if (is(name, "svg") or is(name, "math")) {
                if (!std.mem.endsWith(u8, b[lt..end], "/>")) foreign += 1;
            } else if (foreign == 0) {
                if (rawText(name)) |skip| {
                    const stop = if (is(name, "script")) scriptEnd(b, end) else rawEnd(b, end, name);
                    if (skip and stop > end) spans.push(end, stop, .raw);
                    i = stop;
                }
            }
        } else if (next == '/') {
            const after = at(b, lt + 2);
            if (std.ascii.isAlphabetic(after)) {
                const end = tagEnd(b, lt + 2);
                spans.push(lt, end, .close);
                const name = tagName(b[lt + 2 .. end]);
                if (is(name, "svg") or is(name, "math")) foreign -|= 1;
                i = end;
            } else if (after == '>') {
                i = lt + 3;
            } else if (lt + 2 >= b.len) {
                i = b.len;
            } else {
                i = bogusEnd(b, lt + 2);
                spans.push(lt, i, .comment);
            }
        } else if (next == '!') {
            if (std.mem.startsWith(u8, b[lt..], "<!--")) {
                i = commentEnd(b, lt + 4);
                spans.push(lt, i, .comment);
            } else {
                i = bogusEnd(b, lt + 2);
            }
        } else if (next == '?') {
            i = bogusEnd(b, lt + 2);
            spans.push(lt, i, .comment);
        } else {
            i = lt + 1;
        }
        if (i >= b.len) break;
    }
}

/// The byte at `i`, or 0 past the end.
fn at(b: []const u8, i: usize) u8 {
    return if (i < b.len) b[i] else 0;
}

/// Compares 32 bytes at a time. Most searches end within the first block, so there is no set-up.
fn find(b: []const u8, from: usize, byte: u8) ?usize {
    const width = 32;
    const Block = @Vector(width, u8);
    const want: Block = @splat(byte);
    var i = from;
    while (i + width <= b.len) : (i += width) {
        const block: Block = b[i..][0..width].*;
        const hits: u32 = @bitCast(block == want);
        if (hits != 0) return i + @ctz(hits);
    }
    while (i < b.len) : (i += 1) {
        if (b[i] == byte) return i;
    }
    return null;
}

fn is(name: []const u8, want: []const u8) bool {
    return std.ascii.eqlIgnoreCase(name, want);
}

fn isSpace(c: u8) bool {
    return switch (c) {
        ' ', '\t', '\n', '\r', 0x0c => true,
        else => false,
    };
}

fn tagName(after_lt: []const u8) []const u8 {
    for (after_lt, 0..) |c, n| {
        if (isSpace(c) or c == '/' or c == '>') return after_lt[0..n];
    }
    return after_lt;
}

/// `true` for raw text that can be skipped, `false` for raw text that must stay.
fn rawText(name: []const u8) ?bool {
    for ([_][]const u8{ "script", "style" }) |n| if (is(name, n)) return true;
    for ([_][]const u8{ "title", "textarea", "xmp", "iframe", "noembed", "noframes" }) |n| {
        if (is(name, n)) return false;
    }
    return null;
}

/// Position just after the `>` that ends the tag whose name starts at `from`.
fn tagEnd(b: []const u8, from: usize) usize {
    const State = enum { tag_name, before_name, name, after_name, before_value, bare };
    var state: State = .tag_name;
    var i = from;
    while (i < b.len) {
        const c = b[i];
        i += 1;
        if (c == '>') return i;
        const gap = isSpace(c) or c == '/';
        state = switch (state) {
            .tag_name => if (gap) .before_name else .tag_name,
            // An equals sign here starts an attribute name.
            .before_name => if (gap) .before_name else .name,
            .name => if (c == '=')
                .before_value
            else if (isSpace(c))
                .after_name
            else if (c == '/')
                .before_name
            else
                .name,
            .after_name => if (c == '=')
                .before_value
            else if (isSpace(c))
                .after_name
            else if (c == '/')
                .before_name
            else
                .name,
            .before_value => if (isSpace(c))
                .before_value
            else if (c == '"' or c == '\'') quoted: {
                i = (find(b, i, c) orelse return b.len) + 1;
                break :quoted .before_name;
            } else .bare,
            .bare => if (isSpace(c)) .before_name else .bare,
        };
    }
    return b.len;
}

fn bogusEnd(b: []const u8, i: usize) usize {
    return if (find(b, @min(i, b.len), '>')) |gt| gt + 1 else b.len;
}

/// `i` is just after `<!--`.
fn commentEnd(b: []const u8, i: usize) usize {
    if (std.mem.startsWith(u8, b[i..], ">")) return i + 1;
    if (std.mem.startsWith(u8, b[i..], "->")) return i + 2;
    var from = i;
    while (find(b, from, '>')) |gt| {
        const body = b[i..gt];
        if (std.mem.endsWith(u8, body, "--") or std.mem.endsWith(u8, body, "--!")) return gt + 1;
        from = gt + 1;
    }
    return b.len;
}

/// True when `b[i..]` starts with `name` followed by something that ends a tag name.
fn nameAt(b: []const u8, i: usize, name: []const u8) bool {
    const end = i + name.len;
    return end < b.len and is(b[i..end], name) and (isSpace(b[end]) or b[end] == '/' or b[end] == '>');
}

fn rawEnd(b: []const u8, from: usize, name: []const u8) usize {
    var i = from;
    while (find(b, i, '<')) |lt| {
        if (at(b, lt + 1) == '/' and nameAt(b, lt + 2, name)) return lt;
        i = lt + 1;
    }
    return b.len;
}

/// Scripts have extra states: inside `<!-- ... -->` a nested `<script>` hides the next `</script>`.
fn scriptEnd(b: []const u8, from: usize) usize {
    const Mode = enum { plain, escaped, double };
    var mode: Mode = .plain;
    var i = from;
    while (i < b.len) {
        if (b[i] == '<') {
            const closes = at(b, i + 1) == '/' and nameAt(b, i + 2, "script");
            if (closes and mode != .double) return i;
            if (closes) {
                mode = .escaped;
            } else if (mode == .plain and std.mem.startsWith(u8, b[i..], "<!--")) {
                mode = .escaped;
                // The two dashes can also be the start of `-->`.
                i += 2;
                continue;
            } else if (mode == .escaped and nameAt(b, i + 1, "script")) {
                mode = .double;
            }
            i += 1;
        } else if (b[i] == '-' and mode != .plain and std.mem.startsWith(u8, b[i..], "-->")) {
            mode = .plain;
            i += 3;
        } else if (mode == .plain) {
            i = find(b, i, '<') orelse b.len;
        } else {
            i += 1;
        }
    }
    return b.len;
}

test "reports how much room it needs" {
    const html = "<p>a</p><!-- b --><script>c</script>";
    var few: [2]Span = undefined;
    try std.testing.expectEqual(6, aether_scan(html, html.len, &few, few.len));
    try std.testing.expectEqual(Kind.close, few[1].kind);
    var all: [6]Span = undefined;
    try std.testing.expectEqual(6, aether_scan(html, html.len, &all, all.len));
    try std.testing.expectEqualStrings("c", html[all[4].start..all[4].end]);
    try std.testing.expectEqual(Kind.raw, all[4].kind);
}
