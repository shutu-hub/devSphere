package test

import (
	"context"
	"encoding/json"
	"fmt"
	"math"
	"os"
	"runtime/metrics"
	"time"
)

type workerRuntimeSample struct {
	scheduling *metrics.Float64Histogram
	gcPauses   *metrics.Float64Histogram
	gcCPU      float64
}

func readWorkerRuntime() workerRuntimeSample {
	items := []metrics.Sample{
		{Name: "/sched/latencies:seconds"},
		{Name: "/sched/pauses/total/gc:seconds"},
		{Name: "/cpu/classes/gc/total:cpu-seconds"},
	}
	metrics.Read(items)
	return workerRuntimeSample{items[0].Value.Float64Histogram(), items[1].Value.Float64Histogram(), items[2].Value.Float64()}
}

type histogramWindow struct {
	Count      uint64   `json:"count"`
	P50UpperMs *float64 `json:"p50_upper_ms"`
	P95UpperMs *float64 `json:"p95_upper_ms"`
	P99UpperMs *float64 `json:"p99_upper_ms"`
}

func measureHistogram(before, after *metrics.Float64Histogram) histogramWindow {
	var measured histogramWindow
	for i, count := range after.Counts {
		measured.Count += count - before.Counts[i]
	}
	if measured.Count == 0 {
		return measured
	}
	upper := func(percent uint64) *float64 {
		rank := (measured.Count*percent + 99) / 100
		var seen uint64
		for i, count := range after.Counts {
			seen += count - before.Counts[i]
			if seen >= rank {
				bound := after.Buckets[i+1] * 1000
				if math.IsInf(bound, 0) {
					return nil
				}
				return &bound
			}
		}
		return nil
	}
	measured.P50UpperMs = upper(50)
	measured.P95UpperMs = upper(95)
	measured.P99UpperMs = upper(99)
	return measured
}

func observeWorkerRuntime(ctx context.Context, started time.Time, duration time.Duration) {
	// Runtime metrics must not delay the release of the media window.
	sampleStarted := time.Now()
	before := readWorkerRuntime()
	firstReadFinished := time.Now()
	deadline := started.Add(duration)
	timer := time.NewTimer(time.Until(deadline))
	defer timer.Stop()
	select {
	case <-timer.C:
	case <-ctx.Done():
	}
	finished := time.Now()
	after := readWorkerRuntime()
	lastReadFinished := time.Now()
	result := map[string]any{
		"worker":                 os.Getenv("SYNCWAVE_RTC_MEDIA_LOAD_WORKER"),
		"complete":               !finished.Before(deadline),
		"elapsed_ms":             finished.Sub(started).Milliseconds(),
		"sample_start_offset_ms": sampleStarted.Sub(started).Milliseconds(),
		"first_sample_read_ms":   firstReadFinished.Sub(sampleStarted).Milliseconds(),
		"sample_end_offset_ms":   lastReadFinished.Sub(started).Milliseconds(),
		"scheduler":              measureHistogram(before.scheduling, after.scheduling),
		"gc_pauses":              measureHistogram(before.gcPauses, after.gcPauses),
		"gc_cpu_seconds":         after.gcCPU - before.gcCPU,
	}
	encoded, err := json.Marshal(result)
	if err != nil {
		fmt.Println("SYNCWAVE_RTC_WORKER_RUNTIME_ERROR marshal")
		return
	}
	fmt.Printf("SYNCWAVE_RTC_WORKER_RUNTIME %s\n", encoded)
}
