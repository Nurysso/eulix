// Copyright 2025-2026 Dawood K. (Nurysso)
// SPDX-License-Identifier: Apache-2.0

package checksum

import (
	"os"
	"os/exec"
	"path/filepath"
	"testing"

	"github.com/klauspost/compress/zstd"

	"eulix/internal/utils"
)

// A corrupt FlatBuffers vector length fed to make is a fatal OOM, not a
// recoverable panic, so one flipped byte in checksum.fb.zst used to kill
// the process even though decodeChecksum promises a clean error. Every
// single-byte flip of the decompressed fixture must come back as a checksum
// or an error. The sweep re-executes the test binary (sweepEnv, with the
// address space capped), so a fatal OOM only kills the child and is
// reported here as a normal test failure.
func TestCorruptBuffersAreErrorsOrValues(t *testing.T) {
	if os.Getenv(sweepEnv) != "" {
		limitChildMemory()
		raw, err := os.ReadFile(filepath.Join("testdata", utils.ChecksumFileName))
		if err != nil {
			t.Fatal(err)
		}
		dec, err := zstd.NewReader(nil)
		if err != nil {
			t.Fatal(err)
		}
		defer dec.Close()
		data, err := dec.DecodeAll(raw, nil)
		if err != nil {
			t.Fatal(err)
		}
		if _, err := decodeChecksum(data); err != nil {
			t.Fatalf("intact fixture did not decode: %v", err)
		}
		for i := range data {
			buf := append([]byte(nil), data...)
			buf[i] ^= 0xFF
			_, _ = decodeChecksum(buf) // a result or an error are both fine; dying is not
		}
		return
	}
	cmd := exec.Command(os.Args[0], "-test.run=^TestCorruptBuffersAreErrorsOrValues$")
	cmd.Env = append(os.Environ(), sweepEnv+"=1")
	out, err := cmd.CombinedOutput()
	if err != nil {
		t.Fatalf("sweep with corrupt %s died: %v\n%s", utils.ChecksumFileName, err, out)
	}
}

// sweepEnv marks a re-executed test binary as the corrupt-buffer sweeper.
const sweepEnv = "EULIX_CORRUPT_SWEEP"
