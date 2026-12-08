package zkpow

import "fmt"

// Device values committed in V4 public parameters; they match the Rust Device enum.
const (
	DeviceH100   = 0
	DeviceB200   = 1
	DeviceTensix = 4
)

// checkMineDevice returns nil for devices the node can mine and verify today.
// Tensix is named but rejected until the verifier cache has a Tensix setup.
func checkMineDevice(device int) error {
	switch device {
	case DeviceH100, DeviceB200:
		return nil
	case DeviceTensix:
		return fmt.Errorf("V4 device %d (Tensix) is not enabled on this node: no verifier setup", device)
	default:
		return fmt.Errorf("unsupported V4 mining device %d (0 = H100, 1 = B200)", device)
	}
}
