import Foundation
import Darwin

// The Rust writer takes the same flock before publishing a snapshot. One
// additional byte invalidates every snapshot queued before a clear, including
// snapshots in a running IME when clearing from the standalone settings app.
enum LearningHistory {
    static func clear(in directory: URL) throws {
        let lock = directory.appendingPathComponent(".learning.lock")
        let fd = open(lock.path, O_RDWR | O_CREAT | O_NOFOLLOW | O_CLOEXEC, 0o600)
        guard fd >= 0 else { throw POSIXError(POSIXErrorCode(rawValue: errno) ?? .EIO) }
        defer { close(fd) }
        guard flock(fd, LOCK_EX) == 0 else { throw POSIXError(POSIXErrorCode(rawValue: errno) ?? .EIO) }
        let epoch = lseek(fd, 0, SEEK_END)
        guard epoch >= 0, ftruncate(fd, epoch + 1) == 0 else {
            throw POSIXError(POSIXErrorCode(rawValue: errno) ?? .EIO)
        }
        for name in ["selected.tmp", "selected.tsv"] {
            let file = directory.appendingPathComponent(name)
            if unlink(file.path) < 0 && errno != ENOENT {
                throw POSIXError(POSIXErrorCode(rawValue: errno) ?? .EIO)
            }
        }
    }
}
