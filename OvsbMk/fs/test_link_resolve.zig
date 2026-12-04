const std = @import("std");
const ext2 = @import("ext2_new.zig");
extern fn ext2new_mount() i32;
extern fn ext2new_readlink(path: [*:0]const u8, buf: [*]u8, size: u32) i32;
extern fn ext2new_stat(path: [*:0]const u8, out_size: *u32, out_is_dir: *bool) i32;
extern fn ext2new_read_at(path: [*:0]const u8, buf: [*]u8, size: u32, offset: u32) i32;
const FILE = opaque {};
extern fn fopen(path: [*:0]const u8, mode: [*:0]const u8) ?*FILE;
extern fn fseek(file: *FILE, offset: c_long, whence: c_int) c_int;
extern fn fread(ptr: [*]u8, size: usize, nmemb: usize, file: *FILE) usize;
var disk: ?*FILE = null;
export fn ata_read_sector(lba: u32, buf: [*]u8) i32 {
    const f = disk orelse return -1;
    if (fseek(f, @as(c_long, @intCast(lba)) * 512, 0) != 0) return -1;
    return @intCast(fread(buf, 1, 512, f));
}
export fn ata_write_sector(lba: u32, buf: [*]u8) i32 { _ = lba; _ = buf; return -1; }
export fn serial_puts(s: [*:0]const u8) void { std.debug.print("{s}", .{std.mem.span(s)}); }
export fn serial_putc(c: u8) void { std.debug.print("{c}", .{c}); }

fn mustRead(path: [*:0]const u8, want: []const u8) !void {
    var buf: [64]u8 = undefined;
    const n = ext2new_read_at(path, &buf, buf.len, 0);
    std.debug.print("[test] {s} => n={d} '{s}'\n", .{ std.mem.span(path), n, buf[0..@intCast(@max(n, 0))] });
    try std.testing.expect(n > 0);
    try std.testing.expectEqualStrings(want, buf[0..@intCast(n)]);
}

test "resolvedor: relativo, .., cadeia e absoluto" {
    _ = @import("ext2_new.zig");
    disk = fopen("build/linktest.img", "rb");
    try std.testing.expect(disk != null);
    try std.testing.expectEqual(@as(i32, 0), ext2new_mount());

    try mustRead("/link1/alvo.txt", "alvo\n");
    try mustRead("/link2/b/alvo.txt", "alvo\n");   // alvo relativo com '..'
    try mustRead("/chain", "alvo\n");              // cadeia de 2 symlinks
    try mustRead("/absolute", "alvo\n");
    try mustRead("/a/b/alvo.txt", "alvo\n");
}
