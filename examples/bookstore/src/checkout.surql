BEGIN;
LET $basket = SELECT * FROM ONLY $cart;
IF $basket.revision != $revision OR array::len($basket.lines) = 0 { THROW 'stale cart' };
LET $lines = $basket.lines.map(|$line| {
    LET $product = $line.product;
    LET $book = SELECT * FROM ONLY $product;
    IF !$book.active OR !$book.category.active OR $book.stock < $line.quantity { THROW 'unavailable' };
    RETURN { product: $product, title: $book.title, cents: $book.cents, quantity: $line.quantity };
});
LET $amount = math::sum($lines.map(|$line| $line.cents * $line.quantity));
IF $amount != $total { THROW 'price changed' };
IF $approved {
    FOR $line IN $lines {
        LET $product = $line.product;
        LET $changed = UPDATE ONLY $product SET stock -= $line.quantity WHERE stock >= $line.quantity RETURN VALUE id;
        IF $changed != $product { THROW 'stock changed' };
    };
};
LET $order_id = CREATE ONLY $purchase SET customer=$customer, lines=$lines, total=$amount,
    fulfillment=(IF $approved { 'paid' } ELSE { 'declined' }) RETURN VALUE id;
LET $payment_id = CREATE ONLY $payment SET purchase=$purchase, amount=$amount,
    outcome=(IF $approved { 'approved' } ELSE { 'declined' }) RETURN VALUE id;
LET $updated = UPDATE ONLY $cart SET revision=$next, lines=(IF $approved { [] } ELSE { $basket.lines })
    WHERE revision=$revision RETURN VALUE revision;
IF $order_id != $purchase OR $payment_id != $payment OR $updated != $next { THROW 'checkout incomplete' };
COMMIT;
