// Copyright 2025-2026 Dawood K. (Nurysso)
// SPDX-License-Identifier: Apache-2.0

package kbfile

import (
	"os"
	"os/exec"
	"path/filepath"
	"sort"
	"testing"

	"eulix/internal/utils"
)

// A corrupt FlatBuffers vector length fed to make is a fatal OOM, not a
// recoverable panic, so one flipped byte in a .fb file used to kill
// `eulix mcp` outright even though every reader promises a clean error.
// For each reader, every single-byte flip of its fixture must come back as
// a result or an error. The sweep re-executes the test binary once per
// reader (sweepEnv, with the address space capped), so that a fatal OOM
// only kills the child and is reported here as a normal test failure.
func TestCorruptBuffersAreErrorsOrValues(t *testing.T) {
	if name := os.Getenv(sweepEnv); name != "" {
		limitChildMemory()
		r := corruptReaders()[name]
		data, err := os.ReadFile(filepath.Join("testdata", r.file))
		if err != nil {
			t.Fatal(err)
		}
		path := filepath.Join(t.TempDir(), r.file)
		if err := os.WriteFile(path, data, 0o644); err != nil {
			t.Fatal(err)
		}
		if err := r.read(path); err != nil {
			t.Fatalf("intact fixture did not read: %v", err)
		}
		for i := range data {
			buf := append([]byte(nil), data...)
			buf[i] ^= 0xFF
			if err := os.WriteFile(path, buf, 0o644); err != nil {
				t.Fatal(err)
			}
			_ = r.read(path) // a result or an error are both fine; dying is not
		}
		return
	}
	for _, name := range sortedReaderNames() {
		t.Run(name, func(t *testing.T) {
			cmd := exec.Command(os.Args[0], "-test.run=^TestCorruptBuffersAreErrorsOrValues$")
			cmd.Env = append(os.Environ(), sweepEnv+"="+name)
			out, err := cmd.CombinedOutput()
			if err != nil {
				t.Fatalf("sweep with corrupt %s died: %v\n%s", name, err, out)
			}
		})
	}
}

// sweepEnv marks a re-executed test binary as the corrupt-buffer sweeper
// for one reader.
const sweepEnv = "EULIX_CORRUPT_SWEEP"

type corruptReader struct {
	file string
	read func(string) error
}

func corruptReaders() map[string]corruptReader {
	return map[string]corruptReader{
		EntryPointsFile:  {EntryPointsFile, func(p string) error { _, err := ReadEntryPoints(p); return err }},
		ExternalDepsFile: {ExternalDepsFile, func(p string) error { _, err := ReadExternalDeps(p); return err }},
		MetricsFile:      {MetricsFile, func(p string) error { _, err := ReadMetrics(p); return err }},
		PatternsFile:     {PatternsFile, func(p string) error { _, err := ReadPatterns(p); return err }},
		CallGraphFile:    {CallGraphFile, func(p string) error { _, err := ReadCallGraph(p); return err }},
		IndexFile:        {IndexFile, func(p string) error { _, err := ReadIndex(p); return err }},
		// Hiding one fixture node forces trimCallGraph's rewrite path, which
		// holds the viewer's only allocation.
		"viewer-call-graph": {CallGraphFile, func(p string) error {
			_, err := ViewerCallGraph(p, func(file string) bool { return file != "app/tool.go" })
			return err
		}},
		"walk-kb": {KBFile, func(p string) error {
			return WalkKB(p, nil, func(string, *utils.FileData) error { return nil })
		}},
		"read-kb": {KBFile, func(p string) error { _, err := ReadKB(p); return err }},
	}
}

func sortedReaderNames() []string {
	names := make([]string, 0, len(corruptReaders()))
	for name := range corruptReaders() {
		names = append(names, name)
	}
	sort.Strings(names)
	return names
}
