// Offline installer for the v0.6 compatibility port. Only the port is embedded.
package main

import (
	"bytes"
	"crypto/sha256"
	_ "embed"
	"errors"
	"flag"
	"fmt"
	"os"
	"path/filepath"
	"runtime"
)

//go:embed build/leonida-v06.dll
var dll []byte

//go:embed build/v06/patch.bin
var patch []byte

//go:embed build/v06/patch.json
var manifest []byte

const loaderName = "LeonidaLoader_v0.6.elf"
const loaderSHA = "c4024da2a8e6e1958fb61c83de31e1427ddce7d9740f81f20db515cd6a8dccf0"

// SHA-256 values published with the upstream v1.3.1 release.
var hosts = map[string]string{
	"d3ca942e2c0905c43d046448eab7c949ab3c6d0372744a6db6a99087bf6b7a55": "Linux/Proton",
	"8e0461e4868939d031b71e47aa9490d1a5b1c22535f41941280db9664ea2da96": "Windows NVIDIA",
	"a50d13ed91163236030e2c72ccb65831ed09431790933973930877d6afb95b96": "Windows AMD",
	"26d887c986b60bec49e82927c2afb868598262f0e07a77c381a0245fc2275969": "Windows Intel Arc",
}

type file struct {
	name string
	data []byte
}

func read(path string) ([]byte, error) {
	info, err := os.Stat(path)
	if err != nil {
		return nil, err
	}
	if !info.Mode().IsRegular() || info.Size() > 64<<20 {
		return nil, fmt.Errorf("unexpected file: %s", path)
	}
	return os.ReadFile(path)
}

func digest(b []byte) string { return fmt.Sprintf("%x", sha256.Sum256(b)) }

func install(root, loader string, check bool) error {
	host, err := read(filepath.Join(root, "bin", "larp.exe"))
	if err != nil {
		return fmt.Errorf("select the Larp folder containing bin: %w", err)
	}
	edition, ok := hosts[digest(host)]
	if !ok {
		return errors.New("unsupported larp.exe. Use the official LarpCity v1.3.1 package")
	}
	fmt.Println("LarpCity v1.3.1", edition)
	if edition != "Linux/Proton" {
		fmt.Println("Windows gameplay is experimental and untested.")
	}
	b, err := read(loader)
	if err != nil {
		return fmt.Errorf("provide your own %s: %w", loaderName, err)
	}
	if digest(b) != loaderSHA {
		return fmt.Errorf("unsupported loader. Expected SHA-256 %s", loaderSHA)
	}
	// File offsets are valid only for the exact input verified above.
	files := []file{
		{"leonida-v06/menu.so", b[5236176 : 5236176+1160984]},
		{"leonida-v06/anims.bin", b[6397168 : 6397168+6688629]},
		{"leonida-v06/data.bin", b[13085808 : 13085808+709120]},
		{"leonida-v06/spawn.bin", b[13794928 : 13794928+647136]},
		{"leonida-v06/lhm.bin", b[14442064 : 14442064+131280]},
		{"leonida-v06/patch.bin", patch},
		{"leonida-v06/patch.json", manifest},
		{"leonida-v06.dll", dll},
	}
	mods := filepath.Join(root, "mods")
	for _, path := range []string{mods, filepath.Join(mods, "leonida-v06")} {
		info, e := os.Lstat(path)
		if os.IsNotExist(e) {
			continue
		}
		if e != nil {
			return e
		}
		if !info.IsDir() || info.Mode()&os.ModeSymlink != 0 {
			return fmt.Errorf("expected a regular directory: %s", path)
		}
	}
	var pending []file
	for _, f := range files {
		path := filepath.Join(mods, f.name)
		info, e := os.Lstat(path)
		if os.IsNotExist(e) {
			pending = append(pending, file{path, f.data})
			continue
		}
		if e != nil {
			return e
		}
		if !info.Mode().IsRegular() {
			return fmt.Errorf("unexpected entry: %s", path)
		}
		existing, e := read(path)
		if e != nil {
			return e
		}
		if !bytes.Equal(existing, f.data) {
			return fmt.Errorf("different file already present: %s. Back up the old mod and move it outside mods first", path)
		}
	}
	if len(pending) == 0 {
		fmt.Println("All 8 installed files match.")
		return nil
	}
	if check {
		return fmt.Errorf("%d files missing. Run without -check to install", len(pending))
	}
	if err := os.MkdirAll(filepath.Join(mods, "leonida-v06"), 0755); err != nil {
		return err
	}
	var created []string
	completed := false
	defer func() {
		if !completed {
			for i := len(created) - 1; i >= 0; i-- {
				if e := os.Remove(created[i]); e != nil {
					fmt.Fprintln(os.Stderr, "Could not roll back:", e)
				}
			}
		}
	}()
	// Install the DLL last. Exclusive creation protects existing mods and data.
	for _, f := range pending {
		out, e := os.OpenFile(f.name, os.O_CREATE|os.O_EXCL|os.O_WRONLY, 0644)
		if e != nil {
			return e
		}
		created = append(created, f.name)
		_, writeErr := out.Write(f.data)
		closeErr := out.Close()
		if writeErr != nil {
			return writeErr
		}
		if closeErr != nil {
			return closeErr
		}
		actual, e := read(f.name)
		if e != nil {
			return e
		}
		if !bytes.Equal(actual, f.data) {
			return fmt.Errorf("verification failed: %s", f.name)
		}
	}
	completed = true
	fmt.Println("Installed and verified. Start GTA VI Xbox 1.0.2.1 normally and press F4 in story mode.")
	return nil
}

func run() error {
	exe, err := os.Executable()
	if err != nil {
		return err
	}
	root := flag.String("larp", filepath.Dir(exe), "Larp folder containing bin/larp.exe")
	loader := flag.String("loader", filepath.Join(filepath.Dir(exe), loaderName), "your original v0.6 ELF")
	check := flag.Bool("check", false, "verify installation without writing")
	flag.Parse()
	if flag.NArg() != 0 {
		return errors.New("use -larp and -loader to specify paths")
	}
	fmt.Println("Leonida PC preview | GTA VI Xbox 1.0.2.1 only | close LarpCity before installing")
	return install(*root, *loader, *check)
}
func main() {
	err := run()
	if err != nil {
		fmt.Fprintln(os.Stderr, "Error:", err)
	}
	if runtime.GOOS == "windows" && len(os.Args) == 1 {
		fmt.Println("Press Enter to close.")
		fmt.Scanln()
	}
	if err != nil {
		os.Exit(1)
	}
}
