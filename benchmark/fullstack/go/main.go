// The full-stack suite's Go server: net/http, pgx or mattn/go-sqlite3, encoding/json and html/template.
//
// DATABASE_URL names the database, LISTEN the address and POOL the most connections.
package main

import (
	"bytes"
	"context"
	"database/sql"
	_ "embed"
	"encoding/json"
	"errors"
	"fmt"
	"html/template"
	"log"
	"math/rand/v2"
	"net"
	"net/http"
	"os"
	"runtime"
	"slices"
	"strconv"
	"strings"

	"github.com/jackc/pgx/v5"
	"github.com/jackc/pgx/v5/pgxpool"
	_ "github.com/mattn/go-sqlite3"
)

type message struct {
	Message string `json:"message"`
}

type world struct {
	ID           int32 `json:"id"`
	RandomNumber int32 `json:"randomNumber"`
}

type product struct {
	ID          int32  `json:"id"`
	Name        string `json:"name"`
	Description string `json:"description"`
	PriceCents  int32  `json:"priceCents"`
	Stock       int32  `json:"stock"`
}

type line struct {
	Product    string `json:"product"`
	Quantity   int32  `json:"quantity"`
	PriceCents int32  `json:"priceCents"`
}

type order struct {
	ID         int32  `json:"id"`
	Customer   string `json:"customer"`
	Email      string `json:"email"`
	TotalCents int32  `json:"totalCents"`
	Status     string `json:"status"`
	Lines      []line `json:"lines"`
}

type newLine struct {
	ProductID int32 `json:"productId"`
	Quantity  int32 `json:"quantity"`
}

type newOrder struct {
	CustomerID int32     `json:"customerId"`
	Lines      []newLine `json:"lines"`
}

type created struct {
	ID         int32 `json:"id"`
	TotalCents int32 `json:"totalCents"`
}

const (
	productSQL = "SELECT id, name, description, price_cents, stock FROM products WHERE id = $1"
	worldSQL   = "SELECT id, random_number FROM world WHERE id = $1"
	orderSQL   = "SELECT o.id, c.name AS customer, c.email, o.total_cents, o.status FROM orders o JOIN customers c ON c.id = o.customer_id WHERE o.id = $1"
	linesSQL   = "SELECT p.name AS product, l.quantity, l.price_cents FROM order_lines l JOIN products p ON p.id = l.product_id WHERE l.order_id = $1 ORDER BY l.id"
	takeSQL    = "UPDATE products SET stock = stock - $1 WHERE id = $2 RETURNING price_cents"
	insertSQL  = "INSERT INTO orders (customer_id, total_cents, status) VALUES ($1, $2, $3) RETURNING id"
	updatesSQL = "UPDATE world SET random_number = new.number FROM unnest($1::int[], $2::int[]) AS new (id, number) WHERE world.id = new.id"
	updateSQL  = "UPDATE world SET random_number = $1 WHERE id = $2"
	lineSQL    = "INSERT INTO order_lines (order_id, product_id, quantity, price_cents) VALUES ($1, $2, $3, $4)"
	catalogSQL = "SELECT id, name, description, price_cents, stock FROM products WHERE id > $1 ORDER BY id LIMIT 50"
)

//go:embed catalog.html
var catalogHTML string

var catalogTemplate = template.Must(template.New("catalog").Parse(catalogHTML))

type store interface {
	product(ctx context.Context, id int) (product, error)
	worlds(ctx context.Context, count int) ([]world, error)
	updates(ctx context.Context, count int) ([]world, error)
	order(ctx context.Context, id int) (order, error)
	buy(ctx context.Context, asked newOrder) (created, error)
	catalog(ctx context.Context, after int) ([]product, error)
}

type postgres struct{ pool *pgxpool.Pool }

func (s postgres) product(ctx context.Context, id int) (p product, err error) {
	err = s.pool.QueryRow(ctx, productSQL, id).Scan(&p.ID, &p.Name, &p.Description, &p.PriceCents, &p.Stock)
	return
}

func (s postgres) worlds(ctx context.Context, count int) ([]world, error) {
	worlds := make([]world, count)
	connection, err := s.pool.Acquire(ctx)
	if err != nil {
		return nil, err
	}
	defer connection.Release()
	for i := range worlds {
		if err := connection.QueryRow(ctx, worldSQL, rand.IntN(10000)+1).Scan(&worlds[i].ID, &worlds[i].RandomNumber); err != nil {
			return nil, err
		}
	}
	return worlds, nil
}

// sortedIDs gives the ids a request writes in one order, so two never wait for each other.
func sortedIDs(count int) []int {
	ids := make([]int, count)
	for i := range ids {
		ids[i] = rand.IntN(10000) + 1
	}
	slices.Sort(ids)
	return ids
}

func (s postgres) updates(ctx context.Context, count int) ([]world, error) {
	worlds, ids, numbers := make([]world, count), make([]int32, count), make([]int32, count)
	connection, err := s.pool.Acquire(ctx)
	if err != nil {
		return nil, err
	}
	defer connection.Release()
	for i, id := range sortedIDs(count) {
		if err := connection.QueryRow(ctx, worldSQL, id).Scan(&worlds[i].ID, &worlds[i].RandomNumber); err != nil {
			return nil, err
		}
		worlds[i].RandomNumber = rand.Int32N(10000) + 1
		ids[i], numbers[i] = worlds[i].ID, worlds[i].RandomNumber
	}
	_, err = connection.Exec(ctx, updatesSQL, ids, numbers)
	return worlds, err
}

func (s postgres) order(ctx context.Context, id int) (o order, err error) {
	connection, err := s.pool.Acquire(ctx)
	if err != nil {
		return o, err
	}
	defer connection.Release()
	if err = connection.QueryRow(ctx, orderSQL, id).Scan(&o.ID, &o.Customer, &o.Email, &o.TotalCents, &o.Status); err != nil {
		return o, err
	}
	rows, err := connection.Query(ctx, linesSQL, id)
	if err != nil {
		return o, err
	}
	defer rows.Close()
	o.Lines = make([]line, 0, 4)
	for rows.Next() {
		var l line
		if err = rows.Scan(&l.Product, &l.Quantity, &l.PriceCents); err != nil {
			return o, err
		}
		o.Lines = append(o.Lines, l)
	}
	return o, rows.Err()
}

func (s postgres) buy(ctx context.Context, asked newOrder) (made created, err error) {
	err = pgx.BeginFunc(ctx, s.pool, func(tx pgx.Tx) error {
		prices := make([]int32, len(asked.Lines))
		for i, l := range asked.Lines {
			if err := tx.QueryRow(ctx, takeSQL, l.Quantity, l.ProductID).Scan(&prices[i]); err != nil {
				return err
			}
			made.TotalCents += prices[i] * l.Quantity
		}
		if err := tx.QueryRow(ctx, insertSQL, asked.CustomerID, made.TotalCents, "new").Scan(&made.ID); err != nil {
			return err
		}
		for i, l := range asked.Lines {
			if _, err := tx.Exec(ctx, lineSQL, made.ID, l.ProductID, l.Quantity, prices[i]); err != nil {
				return err
			}
		}
		return nil
	})
	return
}

func (s postgres) catalog(ctx context.Context, after int) ([]product, error) {
	rows, err := s.pool.Query(ctx, catalogSQL, after)
	if err != nil {
		return nil, err
	}
	defer rows.Close()
	products := make([]product, 0, 50)
	for rows.Next() {
		var p product
		if err := rows.Scan(&p.ID, &p.Name, &p.Description, &p.PriceCents, &p.Stock); err != nil {
			return nil, err
		}
		products = append(products, p)
	}
	return products, rows.Err()
}

// sqlite keeps each statement prepared, as database/sql does for a *sql.Stmt.
type sqlite struct {
	db                                                     *sql.DB
	one, world, head, lines, take, insert, addLine, listed, update *sql.Stmt
}

func openSqlite(url string, pool int) sqlite {
	path := strings.TrimPrefix(strings.TrimPrefix(url, "sqlite:"), "//")
	db, err := sql.Open("sqlite3", "file:"+path+"?_journal_mode=WAL&_synchronous=NORMAL&_busy_timeout=10000&_txlock=immediate")
	if err != nil {
		log.Fatal(err)
	}
	db.SetMaxOpenConns(pool)
	db.SetMaxIdleConns(pool)
	prepare := func(text string) *sql.Stmt {
		statement, err := db.Prepare(text)
		if err != nil {
			log.Fatal(err)
		}
		return statement
	}
	return sqlite{db, prepare(productSQL), prepare(worldSQL), prepare(orderSQL), prepare(linesSQL), prepare(takeSQL), prepare(insertSQL), prepare(lineSQL), prepare(catalogSQL), prepare(updateSQL)}
}

func (s sqlite) product(ctx context.Context, id int) (p product, err error) {
	err = s.one.QueryRowContext(ctx, id).Scan(&p.ID, &p.Name, &p.Description, &p.PriceCents, &p.Stock)
	return
}

func (s sqlite) worlds(ctx context.Context, count int) ([]world, error) {
	worlds := make([]world, count)
	for i := range worlds {
		if err := s.world.QueryRowContext(ctx, rand.IntN(10000)+1).Scan(&worlds[i].ID, &worlds[i].RandomNumber); err != nil {
			return nil, err
		}
	}
	return worlds, nil
}

func (s sqlite) updates(ctx context.Context, count int) ([]world, error) {
	worlds := make([]world, count)
	for i, id := range sortedIDs(count) {
		if err := s.world.QueryRowContext(ctx, id).Scan(&worlds[i].ID, &worlds[i].RandomNumber); err != nil {
			return nil, err
		}
		worlds[i].RandomNumber = rand.Int32N(10000) + 1
	}
	tx, err := s.db.BeginTx(ctx, nil)
	if err != nil {
		return nil, err
	}
	defer tx.Rollback()
	update := tx.StmtContext(ctx, s.update)
	for _, w := range worlds {
		if _, err := update.ExecContext(ctx, w.RandomNumber, w.ID); err != nil {
			return nil, err
		}
	}
	return worlds, tx.Commit()
}

func (s sqlite) order(ctx context.Context, id int) (o order, err error) {
	if err = s.head.QueryRowContext(ctx, id).Scan(&o.ID, &o.Customer, &o.Email, &o.TotalCents, &o.Status); err != nil {
		return o, err
	}
	rows, err := s.lines.QueryContext(ctx, id)
	if err != nil {
		return o, err
	}
	defer rows.Close()
	o.Lines = make([]line, 0, 4)
	for rows.Next() {
		var l line
		if err = rows.Scan(&l.Product, &l.Quantity, &l.PriceCents); err != nil {
			return o, err
		}
		o.Lines = append(o.Lines, l)
	}
	return o, rows.Err()
}

func (s sqlite) buy(ctx context.Context, asked newOrder) (made created, err error) {
	tx, err := s.db.BeginTx(ctx, nil)
	if err != nil {
		return made, err
	}
	defer tx.Rollback()
	prices := make([]int32, len(asked.Lines))
	for i, l := range asked.Lines {
		if err = tx.StmtContext(ctx, s.take).QueryRowContext(ctx, l.Quantity, l.ProductID).Scan(&prices[i]); err != nil {
			return made, err
		}
		made.TotalCents += prices[i] * l.Quantity
	}
	if err = tx.StmtContext(ctx, s.insert).QueryRowContext(ctx, asked.CustomerID, made.TotalCents, "new").Scan(&made.ID); err != nil {
		return made, err
	}
	for i, l := range asked.Lines {
		if _, err = tx.StmtContext(ctx, s.addLine).ExecContext(ctx, made.ID, l.ProductID, l.Quantity, prices[i]); err != nil {
			return made, err
		}
	}
	return made, tx.Commit()
}

func (s sqlite) catalog(ctx context.Context, after int) ([]product, error) {
	rows, err := s.listed.QueryContext(ctx, after)
	if err != nil {
		return nil, err
	}
	defer rows.Close()
	products := make([]product, 0, 50)
	for rows.Next() {
		var p product
		if err := rows.Scan(&p.ID, &p.Name, &p.Description, &p.PriceCents, &p.Stock); err != nil {
			return nil, err
		}
		products = append(products, p)
	}
	return products, rows.Err()
}

func answer(w http.ResponseWriter, status int, value any, err error) {
	if err != nil {
		fail(w, err)
		return
	}
	body, err := json.Marshal(value)
	if err != nil {
		fail(w, err)
		return
	}
	w.Header().Set("Content-Type", "application/json")
	w.Header().Set("Content-Length", strconv.Itoa(len(body)))
	w.WriteHeader(status)
	w.Write(body)
}

func fail(w http.ResponseWriter, err error) {
	if errors.Is(err, pgx.ErrNoRows) || errors.Is(err, sql.ErrNoRows) {
		w.WriteHeader(http.StatusNotFound)
		return
	}
	log.Print(err)
	w.WriteHeader(http.StatusInternalServerError)
}

// number reads a whole number the request gave, and answers 400 where there is none.
func number(w http.ResponseWriter, text string) (int, bool) {
	value, err := strconv.Atoi(text)
	if err != nil {
		w.WriteHeader(http.StatusBadRequest)
	}
	return value, err == nil
}

func main() {
	url := os.Getenv("DATABASE_URL")
	pool, err := strconv.Atoi(os.Getenv("POOL"))
	if err != nil {
		pool = 4 * runtime.GOMAXPROCS(0)
	}
	var s store
	if strings.HasPrefix(url, "postgres") {
		config, err := pgxpool.ParseConfig(url)
		if err != nil {
			log.Fatal(err)
		}
		config.MaxConns, config.MinConns = int32(pool), int32(pool)
		made, err := pgxpool.NewWithConfig(context.Background(), config)
		if err != nil {
			log.Fatal(err)
		}
		s = postgres{made}
	} else {
		s = openSqlite(url, pool)
	}
	mux := http.NewServeMux()
	mux.HandleFunc("GET /json", func(w http.ResponseWriter, r *http.Request) {
		answer(w, 200, message{"Hello, World!"}, nil)
	})
	mux.HandleFunc("GET /products/{id}", func(w http.ResponseWriter, r *http.Request) {
		if id, ok := number(w, r.PathValue("id")); ok {
			value, err := s.product(r.Context(), id)
			answer(w, 200, value, err)
		}
	})
	mux.HandleFunc("GET /queries", func(w http.ResponseWriter, r *http.Request) {
		if count, ok := number(w, r.URL.Query().Get("queries")); ok {
			value, err := s.worlds(r.Context(), count)
			answer(w, 200, value, err)
		}
	})
	mux.HandleFunc("POST /updates", func(w http.ResponseWriter, r *http.Request) {
		if count, ok := number(w, r.URL.Query().Get("queries")); ok {
			value, err := s.updates(r.Context(), count)
			answer(w, 200, value, err)
		}
	})
	mux.HandleFunc("GET /orders/{id}", func(w http.ResponseWriter, r *http.Request) {
		if id, ok := number(w, r.PathValue("id")); ok {
			value, err := s.order(r.Context(), id)
			answer(w, 200, value, err)
		}
	})
	mux.HandleFunc("POST /orders", func(w http.ResponseWriter, r *http.Request) {
		var asked newOrder
		if err := json.NewDecoder(r.Body).Decode(&asked); err != nil {
			w.WriteHeader(http.StatusBadRequest)
			return
		}
		// Each order takes its products in one order, so two never wait for each other.
		slices.SortFunc(asked.Lines, func(a, b newLine) int { return int(a.ProductID - b.ProductID) })
		value, err := s.buy(r.Context(), asked)
		answer(w, 201, value, err)
	})
	mux.HandleFunc("GET /catalog", func(w http.ResponseWriter, r *http.Request) {
		if after, ok := number(w, r.URL.Query().Get("after")); ok {
			products, err := s.catalog(r.Context(), after)
			if err != nil {
				fail(w, err)
				return
			}
			var page bytes.Buffer
			if err := catalogTemplate.Execute(&page, map[string]any{"Title": "Catalog", "Products": products}); err != nil {
				fail(w, err)
				return
			}
			w.Header().Set("Content-Type", "text/html; charset=utf-8")
			w.Header().Set("Content-Length", strconv.Itoa(page.Len()))
			w.Write(page.Bytes())
		}
	})
	listen := os.Getenv("LISTEN")
	if listen == "" {
		listen = "127.0.0.1:8082"
	}
	listener, err := net.Listen("tcp", listen)
	if err != nil {
		log.Fatal(err)
	}
	fmt.Printf("Now listening on: http://%s\n", listen)
	log.Fatal(http.Serve(listener, mux))
}
