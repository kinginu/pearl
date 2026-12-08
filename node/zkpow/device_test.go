package zkpow

import (
	"testing"

	"github.com/stretchr/testify/require"
)

func TestCheckMineDevice(t *testing.T) {
	require.NoError(t, checkMineDevice(DeviceH100))
	require.NoError(t, checkMineDevice(DeviceB200))
	require.ErrorContains(t, checkMineDevice(DeviceTensix), "Tensix) is not enabled")
	for _, device := range []int{-1, 2, 3, 5, 256} {
		require.ErrorContains(t, checkMineDevice(device), "unsupported V4 mining device")
	}
}
