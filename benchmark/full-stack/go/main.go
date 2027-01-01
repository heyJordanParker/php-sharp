// The full-stack suite's app in Go, as its users write it: net/http, a pgx pool or database/sql with SQLite,
// encoding/json and html/template. benchmark/full-stack/sharp is the same app in PHP#, and benchmark/full-stack/rust in
// Rust.
//
// Usage: fullstack postgres|sqlite <database> <port> <connections>
package main

import (
	"bytes"
	"context"
	"database/sql"
	"embed"
	"encoding/json"
	"errors"
	"fmt"
	"html/template"
	"log"
	"math/rand/v2"
	"net/http"
	"os"
	"sort"
	"strconv"

	"github.com/jackc/pgx/v5"
	"github.com/jackc/pgx/v5/pgxpool"
	_ "github.com/mattn/go-sqlite3"
)

//go:embed templates
var files embed.FS

var pages = template.Must(template.ParseFS(files, "templates/*.html"))

type message struct {
	Message string `json:"message"`
}

type world struct {
	ID           int `json:"id"`
	RandomNumber int `json:"randomNumber"`
}

type fortune struct {
	ID      int
	Message string
}

type product struct {
	ID          int    `json:"id"`
	Name        string `json:"name"`
	Description string `json:"description"`
	Cents       int    `json:"cents"`
	Stock       int    `json:"stock"`
}

type line struct {
	Product  string `json:"product"`
	Quantity int    `json:"quantity"`
	Cents    int    `json:"cents"`
}

type order struct {
	ID       int    `json:"id"`
	Customer string `json:"customer"`
	Status   string `json:"status"`
	Lines    []line `json:"lines"`
	Total    int    `json:"total"`
}

type newOrder struct {
	CustomerID int `json:"customerId"`
	Lines      []struct {
		ProductID int `json:"productId"`
		Quantity  int `json:"quantity"`
	} `json:"lines"`
}

type receipt struct {
	ID    int `json:"id"`
	Total int `json:"total"`
}

var errNotFound = errors.New("not found")

// store is what the pages read and write, which each database answers.
type store interface {
	world(ctx context.Context, id int) (world, error)
	product(ctx context.Context, id int) (product, error)
	order(ctx context.Context, id int) (order, error)
	add(ctx context.Context, placed newOrder) (receipt, error)
	fortunes(ctx context.Context) ([]fortune, error)
	catalog(ctx context.Context, page int) ([]product, error)
}

const (
	worldSQL   = "SELECT id, random_number FROM world WHERE id = $1"
	productSQL = "SELECT id, name, description, cents, stock FROM products WHERE id = $1"
	orderSQL   = `SELECT o.id, c.name, o.status, p.name, l.quantity, l.cents FROM orders o
		JOIN customers c ON c.id = o.customer_id JOIN order_lines l ON l.order_id = o.id
		JOIN products p ON p.id = l.product_id WHERE o.id = $1 ORDER BY l.id`
	addOrderSQL = "INSERT INTO orders (customer_id, status) VALUES ($1, 'open') RETURNING id"
	centsSQL    = "SELECT cents FROM products WHERE id = $1"
	addLineSQL  = "INSERT INTO order_lines (order_id, product_id, quantity, cents) VALUES ($1, $2, $3, $4)"
	fortuneSQL  = "SELECT id, message FROM fortune"
	catalogSQL  = "SELECT id, name, description, cents, stock FROM products ORDER BY id LIMIT 50 OFFSET $1"
)

type rows interface {
	Next() bool
	Scan(into ...any) error
	Err() error
}

func orderOf(read rows) (order, error) {
	found := order{}
	for read.Next() {
		each := line{}
		if err := read.Scan(&found.ID, &found.Customer, &found.Status, &each.Product, &each.Quantity, &each.Cents); err != nil {
			return found, err
		}
		found.Total += each.Quantity * each.Cents
		found.Lines = append(found.Lines, each)
	}
	if read.Err() == nil && len(found.Lines) == 0 {
		return found, errNotFound
	}
	return found, read.Err()
}

func fortunesOf(read rows) ([]fortune, error) {
	var all []fortune
	for read.Next() {
		each := fortune{}
		if err := read.Scan(&each.ID, &each.Message); err != nil {
			return nil, err
		}
		all = append(all, each)
	}
	return all, read.Err()
}

func productsOf(read rows) ([]product, error) {
	var all []product
	for read.Next() {
		each := product{}
		if err := read.Scan(&each.ID, &each.Name, &each.Description, &each.Cents, &each.Stock); err != nil {
			return nil, err
		}
		all = append(all, each)
	}
	return all, read.Err()
}

type postgres struct{ pool *pgxpool.Pool }

func (s postgres) world(ctx context.Context, id int) (found world, err error) {
	err = s.pool.QueryRow(ctx, worldSQL, id).Scan(&found.ID, &found.RandomNumber)
	return
}

func (s postgres) product(ctx context.Context, id int) (found product, err error) {
	err = s.pool.QueryRow(ctx, productSQL, id).Scan(&found.ID, &found.Name, &found.Description, &found.Cents, &found.Stock)
	return
}

func (s postgres) order(ctx context.Context, id int) (order, error) {
	read, err := s.pool.Query(ctx, orderSQL, id)
	if err != nil {
		return order{}, err
	}
	defer read.Close()
	return orderOf(read)
}

func (s postgres) add(ctx context.Context, placed newOrder) (made receipt, err error) {
	transaction, err := s.pool.Begin(ctx)
	if err != nil {
		return
	}
	defer transaction.Rollback(ctx)
	if err = transaction.QueryRow(ctx, addOrderSQL, placed.CustomerID).Scan(&made.ID); err != nil {
		return
	}
	for _, each := range placed.Lines {
		cents := 0
		if err = transaction.QueryRow(ctx, centsSQL, each.ProductID).Scan(&cents); err != nil {
			return
		}
		if _, err = transaction.Exec(ctx, addLineSQL, made.ID, each.ProductID, each.Quantity, cents); err != nil {
			return
		}
		made.Total += each.Quantity * cents
	}
	return made, transaction.Commit(ctx)
}

func (s postgres) fortunes(ctx context.Context) ([]fortune, error) {
	read, err := s.pool.Query(ctx, fortuneSQL)
	if err != nil {
		return nil, err
	}
	defer read.Close()
	return fortunesOf(read)
}

func (s postgres) catalog(ctx context.Context, page int) ([]product, error) {
	read, err := s.pool.Query(ctx, catalogSQL, (page-1)*50)
	if err != nil {
		return nil, err
	}
	defer read.Close()
	return productsOf(read)
}

// sqlite keeps each statement prepared, since database/sql prepares a query given as text on each call. SQLite lets one
// connection write at a time, so the writes wait in line for the one of their pool, and not each for its lock.
type sqlite struct {
	writes                                                            *sql.DB
	worlds, products, orders, addOrder, cents, addLine, fortune, page *sql.Stmt
}

func (s sqlite) world(ctx context.Context, id int) (found world, err error) {
	err = s.worlds.QueryRowContext(ctx, id).Scan(&found.ID, &found.RandomNumber)
	return
}

func (s sqlite) product(ctx context.Context, id int) (found product, err error) {
	err = s.products.QueryRowContext(ctx, id).Scan(&found.ID, &found.Name, &found.Description, &found.Cents, &found.Stock)
	return
}

func (s sqlite) order(ctx context.Context, id int) (order, error) {
	read, err := s.orders.QueryContext(ctx, id)
	if err != nil {
		return order{}, err
	}
	defer read.Close()
	return orderOf(read)
}

func (s sqlite) add(ctx context.Context, placed newOrder) (made receipt, err error) {
	transaction, err := s.writes.BeginTx(ctx, nil)
	if err != nil {
		return
	}
	defer transaction.Rollback()
	if err = transaction.StmtContext(ctx, s.addOrder).QueryRowContext(ctx, placed.CustomerID).Scan(&made.ID); err != nil {
		return
	}
	for _, each := range placed.Lines {
		cents := 0
		if err = transaction.StmtContext(ctx, s.cents).QueryRowContext(ctx, each.ProductID).Scan(&cents); err != nil {
			return
		}
		if _, err = transaction.StmtContext(ctx, s.addLine).ExecContext(ctx, made.ID, each.ProductID, each.Quantity, cents); err != nil {
			return
		}
		made.Total += each.Quantity * cents
	}
	return made, transaction.Commit()
}

func (s sqlite) fortunes(ctx context.Context) ([]fortune, error) {
	read, err := s.fortune.QueryContext(ctx)
	if err != nil {
		return nil, err
	}
	defer read.Close()
	return fortunesOf(read)
}

func (s sqlite) catalog(ctx context.Context, page int) ([]product, error) {
	read, err := s.page.QueryContext(ctx, (page-1)*50)
	if err != nil {
		return nil, err
	}
	defer read.Close()
	return productsOf(read)
}

func opened(kind, database string, connections int) (store, error) {
	if kind == "postgres" {
		config, err := pgxpool.ParseConfig(database)
		if err != nil {
			return nil, err
		}
		config.MaxConns = int32(connections)
		config.MinConns = int32(connections)
		pool, err := pgxpool.NewWithConfig(context.Background(), config)
		return postgres{pool}, err
	}
	source := "file:" + database + "?_journal_mode=WAL&_synchronous=FULL&_busy_timeout=5000&_txlock=immediate"
	reads, err := sql.Open("sqlite3", source)
	if err != nil {
		return nil, err
	}
	reads.SetMaxOpenConns(connections)
	reads.SetMaxIdleConns(connections)
	writes, err := sql.Open("sqlite3", source)
	if err != nil {
		return nil, err
	}
	writes.SetMaxOpenConns(1)
	made := sqlite{writes: writes}
	for _, each := range []struct {
		into **sql.Stmt
		pool *sql.DB
		text string
	}{
		{&made.worlds, reads, worldSQL}, {&made.products, reads, productSQL}, {&made.orders, reads, orderSQL},
		{&made.fortune, reads, fortuneSQL}, {&made.page, reads, catalogSQL},
		{&made.addOrder, writes, addOrderSQL}, {&made.cents, writes, centsSQL}, {&made.addLine, writes, addLineSQL},
	} {
		if *each.into, err = each.pool.Prepare(each.text); err != nil {
			return nil, err
		}
	}
	return made, nil
}

func failed(w http.ResponseWriter, err error) {
	if errors.Is(err, errNotFound) || errors.Is(err, pgx.ErrNoRows) || errors.Is(err, sql.ErrNoRows) {
		w.WriteHeader(http.StatusNotFound)
		return
	}
	log.Print(err)
	w.WriteHeader(http.StatusInternalServerError)
}

func answer(w http.ResponseWriter, status int, value any) {
	body, err := json.Marshal(value)
	if err != nil {
		failed(w, err)
		return
	}
	w.Header().Set("Content-Type", "application/json")
	w.Header().Set("Content-Length", strconv.Itoa(len(body)))
	w.WriteHeader(status)
	w.Write(body)
}

func show(w http.ResponseWriter, name string, value any) {
	page := bytes.Buffer{}
	if err := pages.ExecuteTemplate(&page, name, value); err != nil {
		failed(w, err)
		return
	}
	w.Header().Set("Content-Type", "text/html; charset=utf-8")
	w.Header().Set("Content-Length", strconv.Itoa(page.Len()))
	w.Write(page.Bytes())
}

// numbered answers a page whose path ends in a number.
func numbered(name string, page func(http.ResponseWriter, *http.Request, int)) http.HandlerFunc {
	return func(w http.ResponseWriter, r *http.Request) {
		number, err := strconv.Atoi(r.PathValue(name))
		if err != nil {
			w.WriteHeader(http.StatusNotFound)
			return
		}
		page(w, r, number)
	}
}

func main() {
	if len(os.Args) != 5 {
		log.Fatal("usage: fullstack postgres|sqlite <database> <port> <connections>")
	}
	connections, err := strconv.Atoi(os.Args[4])
	if err != nil {
		log.Fatal(err)
	}
	data, err := opened(os.Args[1], os.Args[2], connections)
	if err != nil {
		log.Fatal(err)
	}
	http.HandleFunc("GET /plaintext", func(w http.ResponseWriter, r *http.Request) {
		w.Header().Set("Content-Type", "text/plain; charset=utf-8")
		fmt.Fprint(w, "Hello, World!")
	})
	http.HandleFunc("GET /json", func(w http.ResponseWriter, r *http.Request) {
		answer(w, http.StatusOK, message{"Hello, World!"})
	})
	http.HandleFunc("GET /db", func(w http.ResponseWriter, r *http.Request) {
		found, err := data.world(r.Context(), 1+rand.IntN(10000))
		if err != nil {
			failed(w, err)
			return
		}
		answer(w, http.StatusOK, found)
	})
	http.HandleFunc("GET /queries/{count}", numbered("count", func(w http.ResponseWriter, r *http.Request, count int) {
		found := make([]world, count)
		for index := range found {
			var err error
			if found[index], err = data.world(r.Context(), 1+rand.IntN(10000)); err != nil {
				failed(w, err)
				return
			}
		}
		answer(w, http.StatusOK, found)
	}))
	http.HandleFunc("GET /products/{id}", numbered("id", func(w http.ResponseWriter, r *http.Request, id int) {
		found, err := data.product(r.Context(), id)
		if err != nil {
			failed(w, err)
			return
		}
		answer(w, http.StatusOK, found)
	}))
	http.HandleFunc("GET /orders/{id}", numbered("id", func(w http.ResponseWriter, r *http.Request, id int) {
		found, err := data.order(r.Context(), id)
		if err != nil {
			failed(w, err)
			return
		}
		answer(w, http.StatusOK, found)
	}))
	http.HandleFunc("POST /orders", func(w http.ResponseWriter, r *http.Request) {
		placed := newOrder{}
		if err := json.NewDecoder(r.Body).Decode(&placed); err != nil {
			w.WriteHeader(http.StatusBadRequest)
			return
		}
		made, err := data.add(r.Context(), placed)
		if err != nil {
			failed(w, err)
			return
		}
		answer(w, http.StatusCreated, made)
	})
	http.HandleFunc("GET /fortunes", func(w http.ResponseWriter, r *http.Request) {
		all, err := data.fortunes(r.Context())
		if err != nil {
			failed(w, err)
			return
		}
		all = append(all, fortune{0, "Additional fortune added at request time."})
		sort.Slice(all, func(a, b int) bool { return all[a].Message < all[b].Message })
		show(w, "fortunes.html", all)
	})
	http.HandleFunc("GET /catalog/{page}", numbered("page", func(w http.ResponseWriter, r *http.Request, page int) {
		found, err := data.catalog(r.Context(), page)
		if err != nil {
			failed(w, err)
			return
		}
		show(w, "catalog.html", struct {
			Title    string
			Products []product
		}{"Catalog", found})
	}))
	log.Fatal(http.ListenAndServe("127.0.0.1:"+os.Args[3], nil))
}
