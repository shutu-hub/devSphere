package buffer

import (
	"errors"
	"sync/atomic"
	"time"

	"github.com/livekit/mediatransportutil/pkg/bucket"
)

// These counters are compiled only into the native capacity diagnostic.
var syncwaveFixtureAudioBuffer struct {
	enabled         atomic.Bool
	originalIngress atomic.Uint64
	queued          atomic.Uint64
	bucketMiss      atomic.Uint64
	bucketTooOld    atomic.Uint64
	bucketMismatch  atomic.Uint64
	missAgeUS       atomic.Uint64
	missesOver2s    atomic.Uint64
}

func EnableSyncwaveFixtureAudioBuffer() {
	syncwaveFixtureAudioBuffer.enabled.Store(true)
}

type SyncwaveFixtureAudioBufferCounts struct {
	OriginalIngress uint64 `json:"original_ingress"`
	Queued          uint64 `json:"queued"`
	BucketMiss      uint64 `json:"bucket_miss"`
	BucketTooOld    uint64 `json:"bucket_too_old"`
	BucketMismatch  uint64 `json:"bucket_mismatch"`
	MissAgeUS       uint64 `json:"miss_age_us"`
	MissesOver2s    uint64 `json:"misses_over_2s"`
}

func recordSyncwaveFixtureAudioBucketMiss(err error, age time.Duration) {
	syncwaveFixtureAudioBuffer.bucketMiss.Add(1)
	switch {
	case errors.Is(err, bucket.ErrPacketTooOld):
		syncwaveFixtureAudioBuffer.bucketTooOld.Add(1)
	case errors.Is(err, bucket.ErrPacketMismatch):
		syncwaveFixtureAudioBuffer.bucketMismatch.Add(1)
	}
	syncwaveFixtureAudioBuffer.missAgeUS.Add(uint64(max(age.Microseconds(), 0)))
	if age > 2*time.Second {
		syncwaveFixtureAudioBuffer.missesOver2s.Add(1)
	}
}

func SyncwaveFixtureAudioBufferSnapshot() SyncwaveFixtureAudioBufferCounts {
	return SyncwaveFixtureAudioBufferCounts{
		OriginalIngress: syncwaveFixtureAudioBuffer.originalIngress.Load(),
		Queued:          syncwaveFixtureAudioBuffer.queued.Load(),
		BucketMiss:      syncwaveFixtureAudioBuffer.bucketMiss.Load(),
		BucketTooOld:    syncwaveFixtureAudioBuffer.bucketTooOld.Load(),
		BucketMismatch:  syncwaveFixtureAudioBuffer.bucketMismatch.Load(),
		MissAgeUS:       syncwaveFixtureAudioBuffer.missAgeUS.Load(),
		MissesOver2s:    syncwaveFixtureAudioBuffer.missesOver2s.Load(),
	}
}
