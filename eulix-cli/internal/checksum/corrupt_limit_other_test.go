// Copyright 2025-2026 Dawood K. (Nurysso)
// SPDX-License-Identifier: Apache-2.0

//go:build !linux && !darwin && !freebsd && !netbsd && !openbsd && !dragonfly

package checksum

// No RLIMIT_AS here; the giant allocations from a corrupt length fail on
// their own, just not as fast.
func limitChildMemory() {}
