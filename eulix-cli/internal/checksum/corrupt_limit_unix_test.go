// Copyright 2025-2026 Dawood K. (Nurysso)
// SPDX-License-Identifier: Apache-2.0

//go:build linux || darwin || freebsd || netbsd || openbsd || dragonfly

package checksum

import "syscall"

// limitChildMemory caps the sweeper child's address space, so that make
// with a corrupt length fails fast instead of hanging on virtual-memory
// overcommit or waiting for the OOM killer. 4 GiB matches the ulimit -v
// used by the manual corruption sweep.
func limitChildMemory() {
	var r syscall.Rlimit
	if err := syscall.Getrlimit(syscall.RLIMIT_AS, &r); err != nil {
		return
	}
	const max = 4 << 30
	if r.Cur > max {
		r.Cur = max
		_ = syscall.Setrlimit(syscall.RLIMIT_AS, &r)
	}
}
