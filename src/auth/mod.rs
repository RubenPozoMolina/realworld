//! Authentication primitives: JWT (HS256) and Argon2id password hashing.
//! Both modules are pure and unit-tested without a database or network.

pub mod jwt;
pub mod password;
