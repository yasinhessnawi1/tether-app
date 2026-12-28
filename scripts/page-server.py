# The folder `page` as web pages, for the check of a page in a tab. For a made-up home only.
#   python3 page-server.py <folder> <port> [<port for https> <certificate> <key>]
import functools, http.server, ssl, sys, threading

folder, port, *tls = sys.argv[1:]


class Page(http.server.SimpleHTTPRequestHandler):
    # Windows has its own idea of what these are.
    extensions_map = {".html": "text/html", ".js": "text/javascript", ".css": "text/css", ".svg": "image/svg+xml", ".txt": "text/plain", "": "application/octet-stream"}


def serve(port, secure):
    server = http.server.ThreadingHTTPServer(("127.0.0.1", int(port)), functools.partial(Page, directory=folder))
    if secure:
        context = ssl.SSLContext(ssl.PROTOCOL_TLS_SERVER)
        context.load_cert_chain(*secure)
        server.socket = context.wrap_socket(server.socket, server_side=True)
    server.serve_forever()


if tls:
    threading.Thread(target=serve, args=(tls[0], tls[1:]), daemon=True).start()
serve(port, None)
