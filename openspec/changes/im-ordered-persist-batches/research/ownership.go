package main

import (
	"database/sql"
	"errors"
	"os"
	"os/exec"
	"slices"
	"strconv"
	"strings"
	"time"

	"github.com/nats-io/nats.go"
)

const (
	ownershipStream    = "OP_FENCE"
	ownerKey           = "probe:message:owner:persist:0"
	renewOwnerScript   = "if redis.call('GET', KEYS[1]) == ARGV[1] then redis.call('PEXPIRE', KEYS[1], ARGV[2]); return 1 end; return 0"
	releaseOwnerScript = "if redis.call('GET', KEYS[1]) == ARGV[1] then redis.call('DEL', KEYS[1]); return 1 end; return 0"
)

func redis(args ...string) string {
	cli := os.Getenv("ORDERED_PERSIST_REDIS_CLI")
	require(cli != "", "isolated Redis CLI path missing")
	command := exec.Command(cli, append([]string{"-h", "127.0.0.1", "-p", "39228", "--raw"}, args...)...)
	output, err := command.Output()
	must(err)
	return strings.TrimSpace(string(output))
}

func acquireAfterExpiry(owner string, ttl time.Duration) {
	deadline := time.Now().Add(5 * time.Second)
	for time.Now().Before(deadline) {
		if redis("SET", ownerKey, owner, "PX", strconv.FormatInt(ttl.Milliseconds(), 10), "NX") == "OK" {
			return
		}
		time.Sleep(50 * time.Millisecond)
	}
	require(false, "owner did not expire within the probe window")
}

func renew(owner string, ttl time.Duration) bool {
	return redis("EVAL", renewOwnerScript, "1", ownerKey, owner, strconv.FormatInt(ttl.Milliseconds(), 10)) == "1"
}

func verifyDenied(conn *nats.Conn, violations <-chan error, stream string) {
	_, err := conn.Request("$JS.API.STREAM.MSG.GET."+stream, []byte(`{"seq":1}`), 400*time.Millisecond)
	forbidden := errors.Is(err, nats.ErrTimeout) || errors.Is(err, nats.ErrNoResponders)
	select {
	case violation := <-violations:
		require(forbidden && strings.Contains(violation.Error(), "Permissions Violation"), "unexpected denied operation outcome")
	case <-time.After(time.Second):
		require(false, "broker did not report a permissions violation")
	}
}

func measureHeadReads(js nats.JetStreamContext, conn *nats.Conn) {
	for index, payloadBytes := range []int{1024, 64 * 1024, 480 * 1024} {
		subject := "probe.fence.size" + strconv.Itoa(index)
		ack, err := js.Publish(subject, []byte(strings.Repeat("x", payloadBytes)))
		must(err)
		samples := make([]int64, 128)
		for sample := range samples {
			start := time.Now()
			head := firstStored(conn, ownershipStream, subject)
			require(head["streamSeq"] == ack.Sequence && len(head["label"].(string)) == payloadBytes, "head sample identity mismatch")
			samples[sample] = time.Since(start).Microseconds()
		}
		slices.Sort(samples)
		printResult(map[string]any{"scenario": "restricted_head_read_timing", "payloadBytes": payloadBytes,
			"samples": len(samples), "p50Us": samples[63], "p95Us": samples[121], "p99Us": samples[126]})
	}
}

func verifyFetchBudget(admin *nats.Conn, js nats.JetStreamContext) {
	const stream = "OP_BYTES"
	const subject = "probe.bytes.s0"
	const byteLimit = 768 * 1024
	_, err := js.AddStream(&nats.StreamConfig{
		Name: stream, Subjects: []string{subject}, Retention: nats.WorkQueuePolicy,
		Discard: nats.DiscardNew, Storage: nats.FileStorage, MaxBytes: 8 * 1024 * 1024,
	})
	must(err)
	_, err = js.AddConsumer(stream, &nats.ConsumerConfig{
		Durable: consumer, AckPolicy: nats.AckExplicitPolicy, FilterSubject: subject, MaxAckPending: 8,
	})
	must(err)
	payload := []byte(strings.Repeat("x", 480*1024))
	for range 8 {
		_, err := js.Publish(subject, payload)
		must(err)
	}
	delivered, err := bind(admin, stream, subject).Fetch(8, nats.PullMaxBytes(byteLimit), nats.MaxWait(time.Second))
	must(err)
	info, err := js.ConsumerInfo(stream, consumer)
	must(err)
	require(len(delivered) == 1 && len(delivered[0].Data) == len(payload) && info.NumPending == 7, "pull exceeded its encoded byte limit")
	printResult(map[string]any{"scenario": "batch_byte_budget", "limitBytes": byteLimit, "firstFetchBytes": len(delivered[0].Data),
		"firstFetchCount": len(delivered), "remaining": info.NumPending})
}

func exerciseOwnership() {
	require(redis("PING") == "PONG", "isolated Redis unavailable")
	admin := connect("probe-fence-publisher")
	defer admin.Close()
	js, err := admin.JetStream()
	must(err)
	_, err = js.AddStream(&nats.StreamConfig{
		Name: ownershipStream, Subjects: []string{"probe.fence.*"},
		Retention: nats.WorkQueuePolicy, Discard: nats.DiscardNew, Storage: nats.FileStorage, MaxBytes: 1048576,
	})
	must(err)
	const subject = "probe.fence.s0"
	_, err = js.AddConsumer(ownershipStream, &nats.ConsumerConfig{
		Durable: consumer, AckPolicy: nats.AckExplicitPolicy, FilterSubject: subject, MaxAckPending: 8,
		AckWait: 2 * time.Second,
	})
	must(err)
	published, err := js.Publish(subject, []byte("A"))
	must(err)
	violations := make(chan error, 4)
	denied := nats.ErrorHandler(func(_ *nats.Conn, _ *nats.Subscription, err error) { violations <- err })
	legacy := connectActor("probe-current-acl", "persist-legacy", "local-probe-legacy", denied)
	verifyDenied(legacy, violations, ownershipStream)
	legacy.Close()
	newWorker := func(name string) *nats.Conn {
		return connectActor(name, "persist-candidate", "local-probe-candidate", denied)
	}
	first := newWorker("probe-epoch-one")
	verifyDenied(first, violations, "OP_TX")
	require(firstStored(first, ownershipStream, subject)["label"] == "A", "candidate cannot read its head")

	db, err := sql.Open("postgres", "host=127.0.0.1 port=39227 user=probe dbname=postgres sslmode=disable connect_timeout=3")
	must(err)
	defer db.Close()
	_, err = db.Exec("CREATE TABLE fenced_probe_messages (stream_seq bigint PRIMARY KEY, label text NOT NULL)")
	must(err)
	insert := func() *sql.Tx {
		tx, err := db.Begin()
		must(err)
		_, err = tx.Exec("INSERT INTO fenced_probe_messages VALUES ($1, 'A')", published.Sequence)
		must(err)
		return tx
	}
	acquireAfterExpiry("epoch-one", 650*time.Millisecond)
	original := fetch(bind(first, ownershipStream, subject), 1)[0]
	requireDelivery(original, "A", published.Sequence)
	acquireAfterExpiry("epoch-two", 5*time.Second)
	require(!renew("epoch-one", time.Second), "stale owner crossed the transaction entry guard")
	require(redis("EVAL", releaseOwnerScript, "1", ownerKey, "epoch-one") == "0", "old owner deleted its successor")
	var count int
	must(db.QueryRow("SELECT count(*) FROM fenced_probe_messages").Scan(&count))
	require(count == 0, "stale owner left durable data")
	first.Close()

	second := newWorker("probe-epoch-two")
	retry := fetch(bind(second, ownershipStream, subject), 1)[0]
	requireDelivery(retry, "A", published.Sequence)
	require(renew("epoch-two", 650*time.Millisecond), "current owner cannot start the transaction")
	tx := insert()
	// The successor can acquire Redis ownership while PostgreSQL is still
	// working on a transaction begun by the previous owner.
	acquired := make(chan struct{})
	go func() {
		acquireAfterExpiry("epoch-three", 5*time.Second)
		close(acquired)
	}()
	<-acquired
	must(tx.Commit())
	require(!renew("epoch-two", time.Second), "stale owner crossed the post-commit guard")
	second.Close()
	third := newWorker("probe-epoch-three")
	defer third.Close()
	require(firstStored(third, ownershipStream, subject)["streamSeq"] == published.Sequence, "stale epoch removed the head")
	retry = fetch(bind(third, ownershipStream, subject), 1)[0]
	requireDelivery(retry, "A", published.Sequence)
	var label string
	must(db.QueryRow("SELECT label FROM fenced_probe_messages WHERE stream_seq=$1", published.Sequence).Scan(&label))
	require(label == string(retry.Data) && renew("epoch-three", 5*time.Second), "successor cannot confirm durable head")
	must(retry.AckSync())
	left, err := js.ConsumerInfo(ownershipStream, consumer)
	must(err)
	require(left.NumAckPending == 0 && left.NumPending == 0, "successor did not confirm the head")
	must(db.QueryRow("SELECT count(*) FROM fenced_probe_messages").Scan(&count))
	require(count == 1, "replayed head did not keep exactly one durable row")
	printResult(map[string]any{"scenario": "restricted_head_and_owner_handoff", "legacyReadDenied": true,
		"otherStreamDenied": true, "staleEntryRejected": true, "inFlightCommitAfterHandoff": true, "oldAckRejected": true,
		"successorDelivery": received(retry), "persistedRows": count})
	measureHeadReads(js, third)
	verifyFetchBudget(admin, js)
}
