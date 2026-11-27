//@ args = '--chainable-methods all'

// Should have no effect on exports

use std::sync::Mutex;

use ::wit_bindgen_wrpc::bytes::Bytes;
use ::wit_bindgen_wrpc::wrpc_core::{ResourceBorrow, ResourceOwn};

use crate::server::exports::foo::bar::i::{A, B, C, Handler, HandlerA, HandlerB, HandlerC};

static PROPS: Mutex<[(u32, bool); 3]> = Mutex::new([(0, false); 3]);

#[derive(Clone)]
pub struct Component(pub crate::Client);

impl Handler for Component {}

impl HandlerA for Component {
    async fn new(&self) -> ::std::io::Result<ResourceOwn<A>> {
        Ok(ResourceOwn::from(Bytes::from_static(b"a")))
    }

    async fn set_a(
        &self,
        _self_: ResourceBorrow<A>,
        a: u32,
    ) -> ::std::io::Result<()> {
        PROPS.lock().unwrap()[0].0 = a;
        Ok(())
    }

    async fn set_b(
        &self,
        _self_: ResourceBorrow<A>,
        b: bool,
    ) -> ::std::io::Result<()> {
        PROPS.lock().unwrap()[0].1 = b;
        Ok(())
    }

    async fn do_(
        &self,
        _self_: ResourceBorrow<A>,
    ) -> ::std::io::Result<()> {
        Ok(())
    }
}

impl HandlerB for Component {
    async fn new(&self) -> ::std::io::Result<ResourceOwn<B>> {
        Ok(ResourceOwn::from(Bytes::from_static(b"b")))
    }

    async fn set_a(
        &self,
        _self_: ResourceBorrow<B>,
        a: u32,
    ) -> ::std::io::Result<()> {
        PROPS.lock().unwrap()[1].0 = a;
        Ok(())
    }

    async fn set_b(
        &self,
        _self_: ResourceBorrow<B>,
        b: bool,
    ) -> ::std::io::Result<()> {
        PROPS.lock().unwrap()[1].1 = b;
        Ok(())
    }

    async fn do_(
        &self,
        _self_: ResourceBorrow<B>,
    ) -> ::std::io::Result<()> {
        Ok(())
    }
}

impl HandlerC for Component {
    async fn new(&self) -> ::std::io::Result<ResourceOwn<C>> {
        Ok(ResourceOwn::from(Bytes::from_static(b"c")))
    }

    async fn set_a(
        &self,
        _self_: ResourceBorrow<C>,
        a: u32,
    ) -> ::std::io::Result<()> {
        PROPS.lock().unwrap()[2].0 = a;
        Ok(())
    }

    async fn set_b(
        &self,
        _self_: ResourceBorrow<C>,
        b: bool,
    ) -> ::std::io::Result<()> {
        PROPS.lock().unwrap()[2].1 = b;
        Ok(())
    }

    async fn do_(
        &self,
        _self_: ResourceBorrow<C>,
    ) -> ::std::io::Result<()> {
        Ok(())
    }
}
