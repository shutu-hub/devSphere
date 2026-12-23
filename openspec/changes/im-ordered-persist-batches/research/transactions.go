package main

import (
	"database/sql"
	"time"

	_ "github.com/lib/pq"
	"github.com/nats-io/nats.go"
)

const (
	transactionStream = "OP_TX"
	transactionShard  = "probe.tx.s0"
	otherShard        = "probe.tx.s1"
)

type input struct {
	label   string
	room    string
	roomSeq int64
}

func streamSequence(msg *nats.Msg) uint64 {
	metadata, err := msg.Metadata()
	must(err)
	return metadata.Sequence.Stream
}

func requireDelivery(msg *nats.Msg, label string, sequence uint64) {
	require(string(msg.Data) == label && streamSequence(msg) == sequence, "unexpected delivery identity")
}

func requireHead(conn *nats.Conn, subject, label string, sequence uint64) {
	head := firstStored(conn, transactionStream, subject)
	require(head["label"] == label && head["streamSeq"] == sequence, "unexpected stored head")
}

func insertInput(tx *sql.Tx, sequence uint64, item input) {
	_, err := tx.Exec(`INSERT INTO probe_messages(stream_seq, label, room, room_seq)
		VALUES ($1, $2, $3, $4)`, sequence, item.label, item.room, item.roomSeq)
	must(err)
}

func requirePersisted(db *sql.DB, sequence uint64, item input) {
	var saved input
	must(db.QueryRow(`SELECT label, room, room_seq FROM probe_messages WHERE stream_seq = $1`,
		sequence).Scan(&saved.label, &saved.room, &saved.roomSeq))
	require(saved == item, "delivery disagrees with persisted identity")
}

func exerciseTransactions() {
	db, err := sql.Open("postgres", "host=127.0.0.1 port=39227 user=probe dbname=postgres sslmode=disable connect_timeout=3")
	must(err)
	defer db.Close()
	var version string
	must(db.QueryRow("SHOW server_version_num").Scan(&version))
	_, err = db.Exec(`CREATE TABLE probe_messages(
		stream_seq bigint PRIMARY KEY,
		label text NOT NULL,
		room text NOT NULL,
		room_seq bigint NOT NULL,
		UNIQUE(room, room_seq)
	)`)
	must(err)

	admin := connect("probe-transaction-publisher")
	defer admin.Close()
	js, err := admin.JetStream()
	must(err)
	_, err = js.AddStream(&nats.StreamConfig{
		Name: transactionStream, Subjects: []string{"probe.tx.*"},
		Retention: nats.WorkQueuePolicy, Discard: nats.DiscardNew,
		Storage: nats.FileStorage, MaxBytes: 1048576,
	})
	must(err)
	for _, filter := range []struct{ name, subject string }{
		{consumer, transactionShard}, {"persist-s1", otherShard},
	} {
		_, err = js.AddConsumer(transactionStream, &nats.ConsumerConfig{
			Durable: filter.name, AckPolicy: nats.AckExplicitPolicy,
			FilterSubject: filter.subject, MaxAckPending: 8, AckWait: 5 * time.Second,
		})
		must(err)
	}
	publish := func(subject, label string) uint64 {
		ack, err := js.Publish(subject, []byte(label))
		must(err)
		return ack.Sequence
	}
	a := input{"A", "room-a", 1}
	b := input{"B", "room-a", 2}
	c := input{"C", "room-b", 1}
	d := input{"D", "room-a", 3}
	x := input{"X", "room-x", 1}
	aSeq := publish(transactionShard, a.label)
	xSeq := publish(otherShard, x.label)
	bSeq := publish(transactionShard, b.label)
	require(aSeq < xSeq && xSeq < bSeq, "publish did not create a cross-shard gap")

	original := connect("probe-transaction-original")
	originalBatch := fetch(bind(original, transactionStream, transactionShard), 2)
	requireDelivery(originalBatch[0], a.label, aSeq)
	requireDelivery(originalBatch[1], b.label, bSeq)
	uncommitted, err := db.Begin()
	must(err)
	var transactionPID int
	must(uncommitted.QueryRow("SELECT pg_backend_pid()").Scan(&transactionPID))
	insertInput(uncommitted, aSeq, a)
	insertInput(uncommitted, bSeq, b)
	var stopped bool
	must(db.QueryRow("SELECT pg_terminate_backend($1, 3000)", transactionPID).Scan(&stopped))
	require(stopped, "uncommitted transaction connection survived")
	require(uncommitted.Commit() != nil, "terminated transaction unexpectedly committed")
	original.Close()
	var rows int
	must(db.QueryRow("SELECT count(*) FROM probe_messages").Scan(&rows))
	require(rows == 0, "uncommitted records survived PostgreSQL connection termination")

	cSeq := publish(transactionShard, c.label)
	dSeq := publish(transactionShard, d.label)
	takeover := connect("probe-transaction-takeover")
	next := bind(takeover, transactionStream, transactionShard)
	delivered := fetch(next, 2)
	requireDelivery(delivered[0], c.label, cSeq)
	requireDelivery(delivered[1], d.label, dSeq)
	requireHead(admin, transactionShard, a.label, aSeq)
	requireHead(admin, otherShard, x.label, xSeq)
	printResult(map[string]any{
		"scenario": "disconnect_before_commit", "postgresVersionNum": version,
		"rowsAfterDisconnect": rows, "otherShard": event(x.label, xSeq),
		"firstStored": event(a.label, aSeq), "firstTwoDelivered": []any{received(delivered[0]), received(delivered[1])},
	})

	retry, err := next.Fetch(2, nats.MaxWait(8*time.Second))
	must(err)
	require(len(retry) == 2, "older pending inputs were not redelivered")
	requireDelivery(retry[0], a.label, aSeq)
	requireDelivery(retry[1], b.label, bSeq)
	tx, err := db.Begin()
	must(err)
	insertInput(tx, aSeq, a)
	insertInput(tx, bSeq, b)
	must(tx.Commit())
	must(retry[0].AckSync())
	takeover.Close()

	requireHead(admin, transactionShard, b.label, bSeq)
	requirePersisted(db, aSeq, a)
	requirePersisted(db, bSeq, b)
	final := connect("probe-transaction-partial-ack")
	defer final.Close()
	next = bind(final, transactionStream, transactionShard)
	buffered := make(map[uint64]*nats.Msg, 3)
	var ordered []map[string]any
	for _, expected := range []struct {
		item     input
		sequence uint64
	}{{b, bSeq}, {c, cSeq}, {d, dSeq}} {
		requireHead(admin, transactionShard, expected.item.label, expected.sequence)
		deadline := time.Now().Add(8 * time.Second)
		for buffered[expected.sequence] == nil {
			require(time.Now().Before(deadline), "stored head not delivered within the probe window")
			items, err := next.Fetch(1, nats.MaxWait(time.Until(deadline)))
			must(err)
			require(len(items) == 1, "empty head recovery read")
			buffered[streamSequence(items[0])] = items[0]
			require(len(buffered) <= 3, "unexpected delivery outside the synthetic input set")
		}
		msg := buffered[expected.sequence]
		requireDelivery(msg, expected.item.label, expected.sequence)
		if expected.sequence != bSeq {
			tx, err := db.Begin()
			must(err)
			insertInput(tx, expected.sequence, expected.item)
			must(tx.Commit())
		}
		requirePersisted(db, expected.sequence, expected.item)
		must(msg.AckSync())
		delete(buffered, expected.sequence)
		ordered = append(ordered, received(msg))
	}
	must(db.QueryRow("SELECT count(*) FROM probe_messages").Scan(&rows))
	require(rows == 4, "wrong final persisted row count")
	requireHead(admin, otherShard, x.label, xSeq)
	info, err := js.ConsumerInfo(transactionStream, consumer)
	must(err)
	require(info.NumPending == 0 && info.NumAckPending == 0, "target shard did not drain")
	printResult(map[string]any{
		"scenario": "commit_with_partial_ack", "firstStoredAfterPartialAck": event(b.label, bSeq),
		"processedInHeadOrder": ordered, "persistedRows": rows, "otherShardUnchanged": true,
	})
}
