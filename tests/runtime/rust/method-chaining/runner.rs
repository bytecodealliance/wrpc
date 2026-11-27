//@ args = '--chainable-methods foo:bar/i#a,&foo:bar/i#b'

use crate::client::foo::bar::i::A;
use crate::client::foo::bar::i::B;
use crate::client::foo::bar::i::C;

pub async fn run(
    wrpc: &crate::Client,
) -> ::anyhow::Result<()> {
    let mut clt = wrpc.connect().await?;
    let my_a = A::new(&mut clt).await?;
    let my_a = my_a.as_borrow();
    A::set_a(&mut clt, &my_a, 42).await?;
    A::set_b(&mut clt, &my_a, true).await?;
    A::do_(&mut clt, &my_a).await?;

    let my_b = B::new(&mut clt).await?;
    let my_b = my_b.as_borrow();
    B::set_a(&mut clt, &my_b, 42).await?;
    B::set_b(&mut clt, &my_b, true).await?;
    B::do_(&mut clt, &my_b).await?;

    let my_c = C::new(&mut clt).await?;
    let my_c = my_c.as_borrow();
    C::set_a(&mut clt, &my_c, 42).await?;
    C::set_b(&mut clt, &my_c, true).await?;
    C::do_(&mut clt, &my_c).await?;
    Ok(())
}
