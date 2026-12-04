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
    const n = fread(buf, 1, 512, f);
    return @intCast(n);
}
export fn ata_write_sector(lba: u32, buf: [*]u8) i32 {
    _ = lba; _ = buf; return -1;
}
export fn serial_puts(s: [*:0]const u8) void {
    std.debug.print("{s}", .{std.mem.span(s)});
}
export fn serial_putc(c: u8) void {
    std.debug.print("{c}", .{c});
}

fn readlink(path: [*:0]const u8) []const u8 {
    var buf: [256]u8 = undefined;
    const n = ext2new_readlink(path, &buf, buf.len);
    std.debug.print("[test] readlink({s}) => {d}\n", .{ std.mem.span(path), n });
    if (n < 0) return "";
    return buf[0..@intCast(n)];
}

test "FHS ext2: symlink /bin/sh e resolucao de caminhos" {
    _ = ext2;
    disk = fopen("disk.img", "rb");
    try std.testing.expect(disk != null);

    try std.testing.expectEqual(@as(i32, 0), ext2new_mount());

    try std.testing.expectEqualStrings("dash", readlink("/bin/sh"));

    var size: u32 = 0;
    var is_dir: bool = false;
    try std.testing.expectEqual(@as(i32, 0), ext2new_stat("/bin/sh", &size, &is_dir));
    std.debug.print("[test] stat(/bin/sh) size={d} dir={}\n", .{ size, is_dir });
    try std.testing.expect(size > 100000);
    try std.testing.expect(!is_dir);

    var buf: [4]u8 = undefined;
    const n = ext2new_read_at("/bin/sh", &buf, buf.len, 0);
    std.debug.print("[test] read(/bin/sh) n={d} magic={x}\n", .{ n, buf });
    try std.testing.expectEqual(@as(i32, 4), n);
    try std.testing.expectEqualStrings("\x7fELF", &buf);

    for ([_][*:0]const u8{ "/bin", "/lib", "/include", "/etc", "/dev", "/proc", "/sys", "/tmp", "/var", "/home", "/share" }) |p| {
        var z: u32 = 0;
        var d: bool = false;
        try std.testing.expectEqual(@as(i32, 0), ext2new_stat(p, &z, &d));
        try std.testing.expect(d);
    }

    var uz: u32 = 0;
    var ud: bool = false;
    try std.testing.expect(ext2new_stat("/usr", &uz, &ud) != 0);
}
